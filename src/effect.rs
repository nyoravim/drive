use crate::sink::{BoxedSendableSink, Sink};

pub trait Effect<T> {
    fn process(&mut self, input: Vec<T>) -> anyhow::Result<Vec<T>>;
}

pub struct EffectStage<T, E: ?Sized> {
    pub next: BoxedSendableSink<T>,
    pub effect: E,
}

impl<T, E: Effect<T> + ?Sized> Sink<T> for EffectStage<T, E> {
    fn process_buffer(&mut self, data: Vec<T>) -> anyhow::Result<()> {
        let result = self.effect.process(data)?;
        self.next.process_buffer(result)
    }
}
