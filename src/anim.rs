//! Molle per i movimenti: stessi valori del prototipo Figma.

const STIFFNESS: f32 = 320.0;
const DAMPING: f32 = 30.0;

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    v: f32,
    pub target: f32,
}

impl Spring {
    pub fn new(x: f32) -> Self {
        Self { x, v: 0.0, target: x }
    }

    pub fn snap(&mut self) {
        self.x = self.target;
        self.v = 0.0;
    }

    /// Dà una velocità, per proseguire un movimento già iniziato.
    pub fn push(&mut self, v: f32) {
        self.v = v;
    }

    pub fn settled(&self) -> bool {
        self.x == self.target && self.v == 0.0
    }

    /// Avanza la molla. `eps` è la distanza sotto la quale si considera ferma.
    pub fn step(&mut self, dt: f32, eps: f32) {
        // Passi piccoli: il risultato non dipende dalla frequenza dello schermo.
        let n = (dt / 0.002).ceil().max(1.0);
        let h = dt / n;
        for _ in 0..n as u32 {
            self.v += (STIFFNESS * (self.target - self.x) - DAMPING * self.v) * h;
            self.x += self.v * h;
        }
        if (self.target - self.x).abs() < eps && self.v.abs() < eps * 20.0 {
            self.snap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(hz: f32) -> (f32, f32) {
        let mut s = Spring::new(0.0);
        s.target = 100.0;
        let (mut t, mut peak) = (0.0, 0.0f32);
        while !s.settled() {
            s.step(1.0 / hz, 0.1);
            t += 1.0 / hz;
            peak = peak.max(s.x);
            assert!(t < 2.0, "la molla non si ferma");
        }
        (t, peak)
    }

    #[test]
    fn si_ferma_presto_e_rimbalza_poco() {
        for hz in [30.0, 60.0, 144.0] {
            let (t, peak) = run(hz);
            assert!(t < 0.7, "{hz} Hz: {t}s");
            assert!(peak < 103.0, "{hz} Hz: picco {peak}");
        }
    }
}
