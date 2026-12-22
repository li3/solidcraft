//! Operation choices are stored separately from dimensional inputs. Missing
//! options preserve the travel direction and entry used by older documents.
use crate::{
    Res, ensure,
    job::{Kind, Operation, Tool},
};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Climb,
    Conventional,
    Both,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    Plunge,
    Ramp,
    Helix,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    #[default]
    Raster,
    Adaptive,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cutting {
    pub direction: Direction,
    pub entry_type: Entry,
    pub helix_diameter: f64,
    pub pitch: f64,
    pub lead_in: bool,
    pub lead_out: bool,
    pub in_radius: f64,
    pub out_radius: f64,
    pub pattern: Pattern,
    pub optimal_load: f64,
}
impl Operation {
    pub fn options(&self, t: &Tool) -> Cutting {
        if let Some(settings) = self.cutting {
            return settings;
        }
        let edge = self.kind == Kind::EdgeFinish;
        let clear = self.kind == Kind::Clearing;
        let d = t.diameter;
        let direction = if matches!(self.kind, Kind::Pocket | Kind::Face) {
            Direction::Both
        } else if self.clockwise == (self.outside() || edge || clear) {
            Direction::Climb
        } else {
            Direction::Conventional
        };
        Cutting {
            direction,
            entry_type: if self.kind == Kind::Face || edge || clear { Entry::Plunge } else { Entry::Ramp },
            helix_diameter: d * 0.6,
            pitch: (d * 0.1).min(0.5),
            lead_in: edge,
            lead_out: edge,
            in_radius: d / 2. + 2.,
            out_radius: d / 2. + 2.,
            pattern: if clear { Pattern::Adaptive } else { Pattern::Raster },
            optimal_load: d * 0.12,
        }
    }
    pub fn adaptive(&self, t: &Tool) -> bool {
        self.kind == Kind::Clearing || (self.kind == Kind::Pocket && self.options(t).pattern == Pattern::Adaptive)
    }
    pub fn entry_distance(&self, t: &Tool) -> f64 {
        if self.options(t).entry_type == Entry::Ramp { self.ramp } else { 0. }
    }
}
impl Cutting {
    pub fn check(&self, o: &Operation, t: &Tool, depth: f64) -> Res<()> {
        let edge = o.kind == Kind::EdgeFinish;
        let adaptive = o.adaptive(t);
        ensure(!(self.lead_in || self.lead_out) || edge, "Tangent leads need exposed edges")?;
        for (enabled, r) in [(self.lead_in, self.in_radius), (self.lead_out, self.out_radius)] {
            ensure(!enabled || (0.1..=100.).contains(&r), "Choose a lead radius between 0.1 and 100 mm")?;
        }
        if self.entry_type == Entry::Ramp {
            ensure(
                (1.0..=500.).contains(&o.ramp) && o.step.min(depth) / o.ramp <= 0.12,
                "Lengthen the ramp or reduce the stepdown. Maximum slope is 12%.",
            )?;
        }
        if self.entry_type == Entry::Helix {
            ensure(
                !matches!(o.kind, Kind::Profile)
                    && self.helix_diameter >= 0.2
                    && self.helix_diameter <= t.diameter * 0.95
                    && self.pitch >= 0.01
                    && self.pitch <= self.helix_diameter * std::f64::consts::PI * 0.12
                    && (depth / self.pitch).ceil() <= 256.,
                "Check helix diameter and pitch. Keep the slope within 12% and the diameter below 95% of the cutter.",
            )?;
        }
        if edge && self.entry_type != Entry::Plunge {
            ensure(self.lead_in && self.in_radius >= t.radius + 0.5, "For a ramp or helix use a lead-in longer than the form radius plus 0.5 mm")?;
        }
        if adaptive {
            ensure((0.05..=t.diameter * 0.4).contains(&self.optimal_load), "Use a radial load between 0.05 mm and 40% of the cutter diameter.")?;
        }
        Ok(())
    }
}
