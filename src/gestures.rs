//! macOS trackpad gestures gpui 0.2.2 does not expose (pinch, rotate, two-finger double tap).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture { /// NSEvent.magnification delta
    Magnify(f32), /// NSEvent.rotation delta, degrees, counterclockwise positive
    Rotate(f32), SmartMagnify }

/// Install an NSEvent local monitor (magnify | rotate | smartMagnify); events pass through unchanged.
/// Call once on the main thread after the app started. Non-macOS: returns a receiver that never yields.
pub fn install() -> std::sync::mpsc::Receiver<Gesture> { todo!() }
