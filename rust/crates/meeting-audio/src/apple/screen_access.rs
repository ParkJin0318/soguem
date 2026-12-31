use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};

pub fn is_granted() -> bool {
    CGPreflightScreenCaptureAccess()
}

pub fn request() -> bool {
    CGRequestScreenCaptureAccess()
}
