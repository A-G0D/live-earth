//! macOS trackpad gestures gpui 0.2.2 does not expose (pinch, rotate, two-finger double tap).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture { /// NSEvent.magnification delta
    Magnify(f32), /// NSEvent.rotation delta, degrees, counterclockwise positive
    Rotate(f32), SmartMagnify }

/// Install an NSEvent local monitor (magnify | rotate | smartMagnify); events pass through unchanged.
/// Call once on the main thread after the app started. Non-macOS: returns a receiver that never yields.
#[cfg(target_os = "macos")]
pub fn install() -> std::sync::mpsc::Receiver<Gesture> {
    use block::ConcreteBlock;
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};

    // NSEventTypeMagnify = 30, NSEventTypeRotate = 18, NSEventTypeSmartMagnify = 32.
    const MASK: u64 = (1 << 30) | (1 << 18) | (1 << 32);

    let (tx, rx) = std::sync::mpsc::channel();
    let handler = ConcreteBlock::new(move |event: *mut Object| -> *mut Object {
        if !event.is_null() {
            let gesture = unsafe {
                let event_type: u64 = msg_send![event, type];
                match event_type {
                    // NSEventTypeMagnify
                    30 => {
                        let magnification: f64 = msg_send![event, magnification];
                        Some(Gesture::Magnify(magnification as f32))
                    }
                    // NSEventTypeRotate
                    18 => {
                        let rotation: f32 = msg_send![event, rotation];
                        Some(Gesture::Rotate(rotation))
                    }
                    // NSEventTypeSmartMagnify
                    32 => Some(Gesture::SmartMagnify),
                    _ => None,
                }
            };
            if let Some(gesture) = gesture {
                let _ = tx.send(gesture);
            }
        }
        event
    });
    let handler = handler.copy();

    let handler_ptr: *mut Object = &*handler as *const _ as *mut Object;
    unsafe {
        let _: *mut Object = msg_send![
            class!(NSEvent),
            addLocalMonitorForEventsMatchingMask: MASK handler: handler_ptr
        ];
    }
    // The monitor holds the block for the process lifetime; never release it.
    std::mem::forget(handler);

    rx
}

/// Install an NSEvent local monitor (magnify | rotate | smartMagnify); events pass through unchanged.
/// Call once on the main thread after the app started. Non-macOS: returns a receiver that never yields.
#[cfg(not(target_os = "macos"))]
pub fn install() -> std::sync::mpsc::Receiver<Gesture> {
    let (tx, rx) = std::sync::mpsc::channel();
    drop(tx);
    rx
}
