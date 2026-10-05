//! Un solo modo automático a la vez: Fiesta y Luz natural no pueden pisarse,
//! y cualquier comando manual corta el que esté corriendo.

use crate::daylight_mode::Daylight;
use crate::party::Party;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Party,
    Daylight,
}

pub struct AutoModes {
    pub party: Arc<Party>,
    pub daylight: Arc<Daylight>,
}

impl AutoModes {
    pub fn active(&self) -> Option<&'static str> {
        if self.party.running() {
            Some(Party::NAME)
        } else if self.daylight.running() {
            Some(Daylight::NAME)
        } else {
            None
        }
    }

    /// Corta todos los modos menos el indicado. `restore` sólo aplica a los que lo soporten.
    pub async fn stop_others(&self, except: Option<Mode>, restore: bool) -> Vec<&'static str> {
        let mut stopped = Vec::new();
        if except != Some(Mode::Party) && self.party.running() {
            self.party.stop(Some(restore)).await;
            stopped.push(Party::NAME);
        }
        if except != Some(Mode::Daylight) && self.daylight.running() {
            self.daylight.stop();
            stopped.push(Daylight::NAME);
        }
        stopped
    }
}
