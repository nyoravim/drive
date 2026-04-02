use std::{collections::LinkedList, mem};

use anyhow::anyhow;

pub struct AudioQueue<T> {
    queue: LinkedList<Vec<T>>,
}

impl<T: Clone> AudioQueue<T> {
    pub fn new() -> Self {
        Self {
            queue: LinkedList::new(),
        }
    }

    fn take_from_front(&mut self, data: &mut [T], channels: usize) -> anyhow::Result<usize> {
        if let Some(front) = self.queue.front_mut() {
            let buffer_size = data.len();

            let samples_available = front.len();
            let samples_to_fill = buffer_size.min(samples_available);

            let mut spliced = front.split_off(samples_to_fill);
            mem::swap(&mut spliced, front);

            spliced.into_iter().enumerate().for_each(|(i, sample)| {
                for j in 0..channels {
                    data[i * channels + j] = sample.clone()
                }
            });

            if front.is_empty() {
                self.queue.pop_front();
            }

            Ok(samples_to_fill)
        } else {
            Err(anyhow!("no data left to process!"))
        }
    }

    pub fn take_audio(&mut self, channels: usize, data: &mut [T]) -> anyhow::Result<()> {
        let mut offset = 0;
        let buffer_size = data.len() / channels;

        // front buffer may not have all necessary audio data
        while offset < buffer_size {
            let start = offset * channels;
            let end = buffer_size * channels;

            let slice = &mut data[start..end];
            offset += self.take_from_front(slice, channels)?;
        }

        Ok(())
    }

    pub fn put_audio(&mut self, data: Vec<T>) {
        self.queue.push_back(data);
    }
}
