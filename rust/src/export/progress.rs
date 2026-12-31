// SPDX-License-Identifier: GPL-3.0-or-later
//! Export workers never enter the JS runtime. An observed export sends
//! ordered updates to the owning thread and waits for callback completion.
use super::{Coordinates, Result, SecondPassLayerExporter, Stage};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

#[derive(serde::Serialize)]
pub enum Update {
    Dimension(i32, f32),
    Regions(usize),
    End(usize),
    Remaining(usize),
    Start(usize, Coordinates, bool),
    Message(usize, Pass, String),
    Fraction(usize, Pass, f32),
    Chunks(usize, Pass, i32, i32),
}

#[derive(Clone, Copy, serde::Serialize)]
pub enum Pass {
    Region,
    Terrain,
    Ceiling,
    Layers,
    UpperLayers,
    Post,
    Properties,
    Fixups,
}

pub type Notifications = Receiver<(Update, SyncSender<()>)>;

#[derive(Clone, Debug)]
pub struct Observer(SyncSender<(Update, SyncSender<()>)>);
impl Observer {
    pub fn channel() -> (Self, Notifications) {
        let (send, receive) = sync_channel(0);
        (Self(send), receive)
    }
    pub fn send(&self, update: Update) -> Result<()> {
        let (ack, wait) = sync_channel(0);
        self.0.send((update, ack)).map_err(|_| "export cancelled")?;
        wait.recv().map_err(|_| "export cancelled".into())
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Reporter<'a> {
    pub observer: Option<&'a Observer>,
    pub index: usize,
}

impl Reporter<'_> {
    pub fn message(self, pass: Pass, text: &str) -> Result<()> {
        if let Some(out) = self.observer {
            out.send(Update::Message(self.index, pass, text.into()))?;
        }
        Ok(())
    }
    pub fn fraction(self, pass: Pass, fraction: f32) -> Result<()> {
        if let Some(out) = self.observer {
            out.send(Update::Fraction(self.index, pass, fraction))?;
        }
        Ok(())
    }
    // The Java pass visits all 34 x 34 positions. Sparse regions skip
    // empty chunks in Rust, so forward those runs as a single notification.
    pub fn chunks(self, pass: Pass, count: &mut i32, to: i32) -> Result<()> {
        if let Some(out) = self.observer {
            if *count < to {
                out.send(Update::Chunks(self.index, pass, *count, to))?;
                *count = to;
            }
        }
        Ok(())
    }
    // Exclude internal operations such as the spawn chest. WorldPainter
    // counts only actual layer exporters in the second pass denominator.
    pub fn layers(
        self,
        upper: bool,
        active: &mut [&mut (dyn SecondPassLayerExporter + '_)],
        mut run: impl FnMut(&mut dyn SecondPassLayerExporter, Stage) -> Result<()>,
    ) -> Result<()> {
        let stages = [Stage::Carve, Stage::AddFeatures];
        let pass = if upper {
            Pass::UpperLayers
        } else {
            Pass::Layers
        };
        let total: usize = if self.observer.is_some() {
            stages
                .into_iter()
                .map(|stage| {
                    active
                        .iter()
                        .filter(|l| l.timing_layer().is_some() && l.supports(stage))
                        .count()
                })
                .sum()
        } else {
            0
        };
        let mut step = 0;
        for stage in stages {
            for layer in active.iter_mut().filter(|l| l.supports(stage)) {
                let observed = total > 0 && layer.timing_layer().is_some();
                if observed {
                    let name = layer.order().name;
                    let suffix = if upper { " for ceiling" } else { "" };
                    let action = match stage {
                        Stage::Carve => "carve",
                        Stage::AddFeatures => "add_features",
                    };
                    self.message(
                        pass,
                        &format!("Exporting layer {name}{suffix} ({action} stage)"),
                    )?;
                }
                run(*layer, stage)?;
                if observed {
                    step += 1;
                    self.fraction(pass, step as f32 / total as f32)?;
                }
            }
        }
        Ok(())
    }
}
