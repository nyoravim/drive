use std::sync::{Arc, Mutex};

use cpal::{
    Device, InputCallbackInfo, OutputCallbackInfo, SizedSample, Stream, StreamConfig, StreamError,
    traits::{DeviceTrait, StreamTrait},
};

use crate::audioqueue::AudioQueue;

pub trait Sink<T> {
    fn process_buffer(&mut self, data: Vec<T>) -> anyhow::Result<()>;
}

pub type BoxedSendableSink<T> = Box<dyn Sink<T> + Send>;

pub struct OutputSink<T> {
    queue: Arc<Mutex<AudioQueue<T>>>,
}

impl<T: Clone> Sink<T> for OutputSink<T> {
    fn process_buffer(&mut self, data: Vec<T>) -> anyhow::Result<()> {
        let mut lock = self
            .queue
            .lock()
            .expect("failed to lock audio queue mutex!");
        lock.put_audio(data);

        Ok(())
    }
}

fn on_stream_error(err: StreamError) {
    eprintln!("error occurred in stream: {err}");
}

impl<T: SizedSample + Send + 'static> OutputSink<T> {
    pub fn new(device: &Device, config: &StreamConfig) -> anyhow::Result<(Box<Self>, Stream)> {
        let queue = Arc::new(Mutex::new(AudioQueue::new()));
        let output_arc = queue.clone();

        let channels = config.channels as usize;
        let output_stream = device.build_output_stream(
            config,
            move |data: &mut [T], _: &OutputCallbackInfo| {
                let mut lock = output_arc.lock().expect("failed to acquire audio queue!");

                if let Err(err) = lock.take_audio(channels, data) {
                    eprintln!("failed to populate audio buffer: {err}");
                }
            },
            on_stream_error,
            None,
        )?;

        output_stream.play()?;

        let sink = Box::new(Self { queue });
        Ok((sink, output_stream))
    }
}

pub struct InputSource<T> {
    pub next: BoxedSendableSink<T>,
}

fn select_channel<T: Clone>(data: &[T], channels: usize, channel_index: usize) -> Vec<T> {
    data.iter()
        .enumerate()
        .filter_map(|(i, sample)| {
            if i % channels == channel_index {
                Some(sample.clone())
            } else {
                None
            }
        })
        .collect()
}

impl<T: SizedSample + Send + 'static> InputSource<T> {
    pub fn new(
        device: &Device,
        config: &StreamConfig,
        channel_index: usize,
        next: BoxedSendableSink<T>,
    ) -> anyhow::Result<(Arc<Mutex<Self>>, Stream)> {
        let source = Arc::new(Mutex::new(Self { next }));
        let input_arc = source.clone();

        let channels = config.channels as usize;
        let input_stream = device.build_input_stream(
            config,
            move |data: &[T], _: &InputCallbackInfo| {
                let mut lock = input_arc
                    .lock()
                    .expect("failed to lock next sink to process audio!");

                let audio = select_channel(data, channels, channel_index);
                lock.next
                    .process_buffer(audio)
                    .expect("audio processing failed!");
            },
            on_stream_error,
            None,
        )?;

        input_stream.play()?;

        Ok((source, input_stream))
    }
}
