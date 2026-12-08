pub mod vk;

use anyhow::{bail, Result};

use crate::config::OutputMethod;

pub trait TextOutput: Send {
    fn name(&self) -> &'static str;
    fn type_text(&mut self, text: &str) -> Result<()>;

    fn press_enter(&mut self) -> Result<()> {
        self.type_text("\n")
    }
}

pub struct NullOutput;

impl TextOutput for NullOutput {
    fn name(&self) -> &'static str {
        "none"
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        tracing::warn!("вывод отключён, текст: {text}");
        Ok(())
    }

    fn press_enter(&mut self) -> Result<()> {
        Ok(())
    }
}

pub fn create(method: OutputMethod) -> Result<Box<dyn TextOutput>> {
    match method {
        OutputMethod::Auto | OutputMethod::Type => Ok(Box::new(vk::VirtualKeyboard::new()?)),
        OutputMethod::Paste => bail!("режим paste пока не реализован"),
    }
}
