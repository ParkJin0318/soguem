pub const MASCOT_BODY: &str = "M24 9.6 C34.2 9.6 41.4 18.4 42.3 28.2 C43 35.6 36.8 40.4 24 40.4 C11.2 40.4 5 35.6 5.7 28.2 C6.6 18.4 13.8 9.6 24 9.6 Z";

pub struct MascotEyes {
    pub cx: [f64; 2],
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
}

pub const MASCOT_EYES: MascotEyes = MascotEyes { cx: [18.4, 29.6], cy: 26.0, rx: 2.6, ry: 3.4 };
