use std::f64::consts::TAU;

/// A spring described as SwiftUI describes one: roughly how long it takes to settle and how
/// much it overshoots. Springs keep their velocity when their target changes mid-flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub duration: f32,
    /// 0 settles without overshoot; up to 1 bounces more; below 0 settles more slowly.
    pub bounce: f32,
}

impl Spring {
    pub const SMOOTH: Spring = Spring {
        duration: 0.5,
        bounce: 0.0,
    };
    pub const SNAPPY: Spring = Spring {
        duration: 0.3,
        bounce: 0.15,
    };
    pub const BOUNCY: Spring = Spring {
        duration: 0.5,
        bounce: 0.3,
    };

    pub const fn new(duration: f32, bounce: f32) -> Self {
        Self { duration, bounce }
    }

    fn omega_zeta(&self) -> (f64, f64) {
        let omega = TAU / (self.duration.max(0.001) as f64);
        let b = self.bounce.clamp(-0.99, 0.99) as f64;
        let zeta = if b >= 0.0 { 1.0 - b } else { 1.0 / (1.0 + b) };
        (omega, zeta)
    }

    /// Displacement and velocity `t` seconds after release at displacement `x0` with
    /// velocity `v0`, solved exactly rather than stepped.
    pub fn sample(&self, x0: f64, v0: f64, t: f64) -> (f64, f64) {
        let (w, z) = self.omega_zeta();
        if z < 1.0 {
            let a = z * w;
            let wd = w * (1.0 - z * z).sqrt();
            let b = (v0 + a * x0) / wd;
            let (s, c) = (wd * t).sin_cos();
            let e = (-a * t).exp();
            (
                e * (x0 * c + b * s),
                e * (v0 * c - (a * v0 + w * w * x0) / wd * s),
            )
        } else if z == 1.0 {
            let e = (-w * t).exp();
            let b = v0 + w * x0;
            (e * (x0 + b * t), e * (v0 - w * b * t))
        } else {
            let root = (z * z - 1.0).sqrt();
            let r1 = -w * (z - root);
            let r2 = -w * (z + root);
            let c2 = (v0 - r1 * x0) / (r2 - r1);
            let c1 = x0 - c2;
            let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
            (c1 * e1 + c2 * e2, r1 * c1 * e1 + r2 * c2 * e2)
        }
    }
}

/// One animated value: where a spring is heading, and where it was released from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Track {
    target: f64,
    x0: f64,
    v0: f64,
    start: f64,
    spring: Spring,
    epsilon: f64,
}

impl Track {
    pub(crate) fn new(from: f32, to: f32, spring: Spring, now: f64, epsilon: f32) -> Self {
        Self {
            target: to as f64,
            x0: from as f64 - to as f64,
            v0: 0.0,
            start: now,
            spring,
            epsilon: epsilon as f64,
        }
    }

    /// Like [`Track::new`], released already moving at `velocity` units a second.
    pub(crate) fn moving(
        from: f32,
        to: f32,
        velocity: f32,
        spring: Spring,
        now: f64,
        epsilon: f32,
    ) -> Self {
        Self {
            v0: velocity as f64,
            ..Self::new(from, to, spring, now, epsilon)
        }
    }

    pub(crate) fn value(&self, now: f64) -> f32 {
        let (x, _) = self
            .spring
            .sample(self.x0, self.v0, (now - self.start).max(0.0));
        (self.target + x) as f32
    }

    pub(crate) fn target(&self) -> f32 {
        self.target as f32
    }

    /// Heads for `to` from wherever the value is at `now`, keeping its velocity.
    pub(crate) fn retarget(&mut self, to: f32, spring: Spring, now: f64) {
        let (x, v) = self
            .spring
            .sample(self.x0, self.v0, (now - self.start).max(0.0));
        let current = self.target + x;
        self.target = to as f64;
        self.x0 = current - self.target;
        self.v0 = v;
        self.start = now;
        self.spring = spring;
    }

    pub(crate) fn settled(&self, now: f64) -> bool {
        let (x, v) = self
            .spring
            .sample(self.x0, self.v0, (now - self.start).max(0.0));
        let (w, _) = self.spring.omega_zeta();
        x.abs() < self.epsilon && v.abs() < self.epsilon * w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_starts_where_released_and_settles_on_its_target() {
        for spring in [
            Spring::SMOOTH,
            Spring::SNAPPY,
            Spring::BOUNCY,
            Spring::new(0.4, -0.5),
        ] {
            let (x, v) = spring.sample(100.0, 0.0, 0.0);
            assert!((x - 100.0).abs() < 1e-9 && v.abs() < 1e-9, "{spring:?}");
            let (x, _) = spring.sample(100.0, 0.0, 3.0);
            assert!(x.abs() < 0.01, "{spring:?} at 3 s: {x}");
        }
    }

    #[test]
    fn velocity_matches_the_slope_of_displacement() {
        for spring in [Spring::SMOOTH, Spring::BOUNCY, Spring::new(0.4, -0.5)] {
            let t = 0.1;
            let h = 1e-6;
            let (a, _) = spring.sample(50.0, 20.0, t - h);
            let (b, _) = spring.sample(50.0, 20.0, t + h);
            let (_, v) = spring.sample(50.0, 20.0, t);
            assert!(((b - a) / (2.0 * h) - v).abs() < 1e-3, "{spring:?}");
        }
    }

    #[test]
    fn a_bouncy_spring_overshoots_and_a_smooth_one_does_not() {
        let min = |s: Spring| {
            (0..200)
                .map(|i| s.sample(1.0, 0.0, i as f64 / 100.0).0)
                .fold(f64::MAX, f64::min)
        };
        assert!(min(Spring::BOUNCY) < -0.01);
        assert!(min(Spring::SMOOTH) > -1e-6);
    }

    #[test]
    fn retargeting_keeps_position_and_velocity() {
        let mut t = Track::new(0.0, 100.0, Spring::SMOOTH, 0.0, 0.1);
        let before = t.value(0.1);
        t.retarget(-50.0, Spring::SMOOTH, 0.1);
        assert!((t.value(0.1) - before).abs() < 1e-3);
        assert!(
            t.value(0.11) > before,
            "it keeps moving the way it was going for a moment"
        );
        assert!(t.settled(5.0));
        assert_eq!(t.target(), -50.0);
    }
}
