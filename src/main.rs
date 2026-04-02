mod audioqueue;
mod effect;
mod sink;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use cpal::{
    StreamConfig,
    traits::{DeviceTrait, HostTrait},
};

use crate::{
    effect::{Effect, EffectStage},
    sink::{InputSource, OutputSink},
};

struct Fuzz {
    gain: f32,
}

impl Effect<f32> for Fuzz {
    fn process(&mut self, input: Vec<f32>) -> anyhow::Result<Vec<f32>> {
        Ok(input
            .into_iter()
            .map(|sample| (sample * self.gain).clamp(-1.0, 1.0))
            .collect())
    }
}

fn main() -> anyhow::Result<()> {
    let host = cpal::default_host();

    let input_device = host
        .default_input_device()
        .expect("failed to open input device");
    let output_device = host
        .default_output_device()
        .expect("failed to open output device");

    println!("using input device {}", input_device.id()?);
    println!("using output device {}", output_device.id()?);

    let config: StreamConfig = input_device.default_input_config()?.into();
    println!("config: {:?}", &config);

    let (output_sink, output_stream) = OutputSink::new(&output_device, &config)?;

    let gain_stage = Box::new(EffectStage {
        next: output_sink,
        effect: Fuzz { gain: 2.0 },
    });

    let (input_source, input_stream) =
        InputSource::<f32>::new(&input_device, &config, 1, gain_stage)?;

    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();

    ctrlc::set_handler(move || {
        r.store(false, Ordering::SeqCst);
    })?;

    loop {
        thread::sleep(Duration::from_millis(1));

        if !running.load(Ordering::SeqCst) {
            break;
        }
    }

    drop(input_stream);
    drop(output_stream);
    drop(input_source);

    println!("done!");

    Ok(())
}
