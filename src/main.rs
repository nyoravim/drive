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

struct Distortion {
    gain: f32,
    level: f32,
}

impl Distortion {
    fn apply(&self, sample: f32) -> f32 {
        let amplified = sample * self.gain;

        if amplified.abs() > self.level {
            let bound = amplified.signum() * self.level;
            let excess = amplified - bound;

            bound - excess
        } else {
            amplified
        }
    }
}

impl Effect<f32> for Distortion {
    fn process(&mut self, input: Vec<f32>) -> Vec<f32> {
        input.into_iter().map(|sample| self.apply(sample)).collect()
    }
}

struct Compressor {
    // smoothing curve parameters
    threshold: f32,
    smooth_width: f32,

    // ratio of input:output
    ratio: f32,
}

fn sample_to_decibels(sample: f32) -> Option<f32> {
    if sample == 0.0 {
        None
    } else {
        Some(10.0 * (sample * sample).log10())
    }
}

fn decibels_to_amplitude(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

fn quadratic_bezier(a: f32, b: f32, c: f32, t: f32) -> f32 {
    t * t * (a - 2.0 * b + c) + t * 2.0 * (b - a) + a
}

impl Compressor {
    // three parts: linear 1:1 line before "curve_start"
    // quadratic bezier between curve_start and curve_start + smooth_width
    // reduced linear line after curve_start + smooth_width
    fn apply_volume_curve(&self, db: f32) -> f32 {
        let curve_start = self.threshold - self.smooth_width / 2.0;
        let excess = db - curve_start;

        if excess <= 0.0 {
            // before smoothing; unaltered
            return db;
        }

        if excess >= self.smooth_width {
            // after smoothing; reduced
            return self.threshold + (db - self.threshold) / self.ratio;
        }

        let c = self.threshold + self.smooth_width / (2.0 * self.ratio);
        let t = excess / self.smooth_width;

        quadratic_bezier(curve_start, self.threshold, c, t)
    }

    fn calculate_reduction(&self, db: f32) -> f32 {
        let output = self.apply_volume_curve(db);
        (db - output).max(0.0)
    }
}

impl Effect<f32> for Compressor {
    fn process(&mut self, input: Vec<f32>) -> Vec<f32> {
        let db: Vec<_> = input
            .into_iter()
            .map(|sample| (sample, sample_to_decibels(sample)))
            .collect();
        let reduction = db
            .iter()
            .cloned()
            .filter_map(|(_, db)| db.map(|x| self.calculate_reduction(x)))
            .max_by(|x, y| x.partial_cmp(y).unwrap())
            .unwrap();

        db.into_iter()
            .map(|(sample, db)| {
                db.map_or(0.0, |x| {
                    decibels_to_amplitude(x - reduction) * sample.signum()
                })
            })
            .collect()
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

    let compressor = Box::new(EffectStage {
        next: output_sink,
        effect: Compressor {
            threshold: -10.0,
            smooth_width: 20.0,
            ratio: 2.0,
        },
    });

    let gain_stage = Box::new(EffectStage {
        next: compressor,
        effect: Distortion {
            gain: 2.0,
            level: 1.0,
        },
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
