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
    tone: f32,

    x_0: f32,
    y_0: f32,
}

fn fold_sample(sample: f32, level: f32) -> f32 {
    let abs = sample.abs();
    let excess = abs - level;

    if excess > 0.0 {
        (level - excess / level) * sample.signum()
    } else {
        sample
    }
}

impl Distortion {
    fn high_pass(&mut self, x: f32) -> f32 {
        let rc = 1.0 + self.tone;
        let alpha = rc / (1.0 + rc);
        let y = alpha * (self.y_0 + x - self.x_0);

        self.x_0 = x;
        self.y_0 = y;

        y
    }

    fn apply(&mut self, mut sample: f32) -> f32 {
        sample *= self.gain;
        sample = fold_sample(sample, self.level);
        sample = self.high_pass(sample);

        sample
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

    attack: f32,
    decay: f32,

    target_reduction: f32,
    smoothed_reduction: f32,

    sample_rate: u32,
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
        let dt = input.len() as f32 / self.sample_rate as f32;
        let attack = dt * self.attack;
        let decay = dt * self.decay;

        let db: Vec<_> = input
            .into_iter()
            .map(|sample| (sample, sample_to_decibels(sample)))
            .collect();

        let reduction = db
            .iter()
            .cloned()
            .filter_map(|(_, db)| db.map(|x| self.calculate_reduction(x)))
            .max_by(|x, y| x.partial_cmp(y).expect("uncomparable number found (???)"))
            .unwrap_or(0.0)
            .max(0.0);

        if reduction > self.target_reduction {
            self.target_reduction = reduction;
        }

        self.smoothed_reduction += (self.target_reduction - self.smoothed_reduction) * attack;
        self.target_reduction -= self.target_reduction * decay;

        db.into_iter()
            .map(|(sample, db)| {
                db.map_or(0.0, |x| {
                    decibels_to_amplitude(x - self.smoothed_reduction) * sample.signum()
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

    let gain_stage = Box::new(EffectStage {
        next: output_sink,
        effect: Distortion {
            gain: 5.0,
            level: 1.0,
            tone: 0.5,

            x_0: 0.0,
            y_0: 0.0,
        },
    });

    let compressor = Box::new(EffectStage {
        next: gain_stage,
        effect: Compressor {
            threshold: -5.0,
            smooth_width: 5.0,
            ratio: 2.5,
            attack: 0.5,
            decay: 0.5,

            target_reduction: 0.0,
            smoothed_reduction: 0.0,
            sample_rate: config.sample_rate,
        },
    });

    let (input_source, input_stream) = InputSource::new(&input_device, &config, 1, compressor)?;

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
