use super::*;
use crate::engine::surface_scheduling::ScrollActivityTracker;

#[derive(Clone, Copy)]
pub(super) struct Gesture {
    pub host: Domain,
    pub delta: [f64; 2],
}
#[derive(Clone, Copy)]
struct Intent {
    gesture: Gesture,
    at: f64,
    confirmed: Domain,
    provisional: Domain,
}

pub(super) struct Activity {
    pub tail_ms: f64,
    tracker: ScrollActivityTracker,
    prior: BTreeMap<Id, [f64; 2]>,
    owned: BTreeMap<Id, f64>,
    pending: Option<Intent>,
    pub active: Domain,
}
impl Default for Activity {
    fn default() -> Self {
        Self::with_tail(250.)
    }
}
impl Activity {
    pub fn with_tail(tail_ms: f64) -> Self {
        Self {
            tail_ms,
            tracker: ScrollActivityTracker::new(tail_ms),
            prior: Default::default(),
            owned: Default::default(),
            pending: None,
            active: None,
        }
    }
    pub fn active_at(&self, at: f64) -> Domain {
        self.pending
            .filter(|p| at - p.at <= self.tail_ms)
            .and_then(|p| p.provisional)
            .or(self.active)
    }
    pub fn update(
        &mut self,
        scene: &Scene,
        samples: &BTreeMap<Id, [f64; 2]>,
        gestures: &[Gesture],
        at: f64,
    ) {
        self.prior.retain(|id, _| scene.hosts.contains_key(id));
        self.owned.retain(|id, _| scene.hosts.contains_key(id));
        // A wheel may precede the native offset sample. New input supersedes
        // an unresolved prediction, especially on reversal.
        let pending = self.pending.take().filter(|p| {
            gestures.is_empty()
                && at - p.at <= self.tail_ms
                && p.confirmed
                    .or(p.gesture.host)
                    .is_some_and(|id| scene.hosts.contains_key(&id))
        });
        let fresh = gestures.iter().map(|&gesture| Intent {
            gesture,
            at,
            confirmed: None,
            provisional: None,
        });
        for mut intent in fresh.chain(pending) {
            let g = intent.gesture;
            let axis = usize::from(g.delta[1].abs() >= g.delta[0].abs());
            let sign = g.delta[axis].signum();
            if g.delta[axis] == 0. {
                continue;
            }
            let moved = |id: &Id| {
                samples
                    .get(id)
                    .zip(self.prior.get(id))
                    .is_some_and(|(s, p)| (s[axis] - p[axis]) * sign > 0.1)
            };
            let mut cursor = intent.confirmed.or(g.host);
            let mut capable = None;
            let mut measured = None;
            for _ in 0..scene.hosts.len() {
                let Some(id) = cursor else { break };
                let Some(h) = scene.hosts.get(&id) else { break };
                if moved(&id) {
                    self.owned.insert(id, at);
                    // When a single sample crosses a boundary, the outer host
                    // receives the remainder after the inner reaches its limit.
                    if measured
                        .is_none_or(|prior| scene.hosts[&prior].clamp(axis, sign).abs() <= 0.1)
                    {
                        measured = Some(id);
                    }
                }
                if capable.is_none() && h.clamp(axis, sign).abs() > 0.1 {
                    capable = Some(id);
                }
                // Once observed, momentum stays with its host until it reaches
                // the boundary. An independently moving ancestor cannot steal it.
                if intent.confirmed == Some(id) && h.clamp(axis, sign).abs() > 0.1 {
                    break;
                }
                cursor = h.parent;
            }
            if g.host.is_none() && !gestures.is_empty() {
                let mut candidates = samples.keys().filter(|id| moved(id));
                if let Some(&id) = candidates.next() {
                    if candidates.next().is_none() {
                        self.owned.insert(id, at);
                        measured = Some(id);
                    }
                }
            }
            if let Some(id) = measured {
                self.active = Some(id);
                intent.confirmed = Some(id);
                intent.provisional = None;
                intent.at = at;
            } else if intent.confirmed.is_none() {
                intent.provisional = capable;
            }
            self.pending =
                (intent.confirmed.is_some() || intent.provisional.is_some()).then_some(intent);
        }
        for (&id, h) in &scene.hosts {
            let pos = *samples.get(&id).unwrap_or(&h.offset);
            let geometry = format!("{:?}:{:?}:{:?}", h.viewport, h.origin, h.basis);
            self.tracker
                .observe_viewport(id, pos, h.viewport, at, &geometry);
            if self.owned.get(&id).is_some_and(|t| at - *t <= self.tail_ms)
                && self
                    .prior
                    .get(&id)
                    .is_some_and(|p| (0..2).any(|i| (pos[i] - p[i]).abs() > 0.1))
            {
                self.owned.insert(id, at);
            }
            self.prior.insert(id, pos);
        }
        if self.active.is_none_or(|id| !scene.hosts.contains_key(&id)) {
            self.active = scene
                .hosts
                .values()
                .filter(|h| h.parent.is_none() && (0..2).any(|i| h.content[i] > h.viewport[i]))
                .max_by(|a, b| a.bounds.area().total_cmp(&b.bounds.area()))
                .map(|h| h.id);
        }
    }
    pub fn project(&self, mut scene: Scene, at: f64, horizon: f64) -> Scene {
        scene.active = self.active_at(at);
        scene.direction = [0, 0];
        for h in scene.hosts.values_mut() {
            h.travel = [0., 0.];
            let a = self.tracker.get(h.id, at);
            if self.owned.get(&h.id).is_none_or(|t| at - *t > self.tail_ms) {
                continue;
            }
            if Some(h.id) == scene.active {
                scene.direction = a.direction.map(|x| x as i8);
            }
            h.travel = [0, 1].map(|i| {
                a.direction[i]
                    * (a.speed[i] * horizon)
                        .min(PreparationPolicy::default().max_viewports * h.viewport[i])
            });
        }
        scene
    }
}
