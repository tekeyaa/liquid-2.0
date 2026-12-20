// The only bridge from native window input to DOM input.
// No page receives keystrokes while the browser's own address editor is focused.
use servo::{Code, Key, KeyState, KeyboardEvent, Location, Modifiers, NamedKey};
use winit::{event::{ElementState, KeyEvent}, keyboard::{Key as WKey, KeyCode, KeyLocation, ModifiersState, NamedKey as WNamed, PhysicalKey}};

pub fn modifiers(state: ModifiersState) -> Modifiers {
    let mut m = Modifiers::empty();
    m.set(Modifiers::CONTROL, state.control_key());
    m.set(Modifiers::SHIFT, state.shift_key());
    m.set(Modifiers::ALT, state.alt_key());
    m.set(Modifiers::META, state.super_key());
    m
}

pub fn keyboard(event: &KeyEvent, mods: ModifiersState) -> KeyboardEvent {
    let key = match &event.logical_key {
        WKey::Character(value) => Key::Character(value.to_string()),
        WKey::Named(key) => Key::Named(match key {
            WNamed::Enter => NamedKey::Enter,
            WNamed::Tab => NamedKey::Tab,
            WNamed::Escape => NamedKey::Escape,
            WNamed::Backspace => NamedKey::Backspace,
            WNamed::Delete => NamedKey::Delete,
            WNamed::Insert => NamedKey::Insert,
            WNamed::ArrowLeft => NamedKey::ArrowLeft,
            WNamed::ArrowRight => NamedKey::ArrowRight,
            WNamed::ArrowUp => NamedKey::ArrowUp,
            WNamed::ArrowDown => NamedKey::ArrowDown,
            WNamed::Home => NamedKey::Home,
            WNamed::End => NamedKey::End,
            WNamed::PageUp => NamedKey::PageUp,
            WNamed::PageDown => NamedKey::PageDown,
            WNamed::Shift => NamedKey::Shift,
            WNamed::Control => NamedKey::Control,
            WNamed::Alt => NamedKey::Alt,
            WNamed::Super => NamedKey::Meta,
            WNamed::F1 => NamedKey::F1,
            WNamed::F2 => NamedKey::F2,
            WNamed::F3 => NamedKey::F3,
            WNamed::F4 => NamedKey::F4,
            WNamed::F5 => NamedKey::F5,
            WNamed::F6 => NamedKey::F6,
            WNamed::F7 => NamedKey::F7,
            WNamed::F8 => NamedKey::F8,
            WNamed::F9 => NamedKey::F9,
            WNamed::F10 => NamedKey::F10,
            WNamed::F11 => NamedKey::F11,
            WNamed::F12 => NamedKey::F12,
            WNamed::Space => return KeyboardEvent::new_without_event(state(event), Key::Character(" ".into()), Code::Space, location(event), modifiers(mods), event.repeat, false),
            _ => NamedKey::Unidentified,
        }),
        _ => Key::Named(NamedKey::Unidentified),
    };
    KeyboardEvent::new_without_event(state(event), key, code(event), location(event), modifiers(mods), event.repeat, false)
}

fn state(event: &KeyEvent) -> KeyState {
    match event.state { ElementState::Pressed => KeyState::Down, ElementState::Released => KeyState::Up }
}
fn location(event: &KeyEvent) -> Location {
    match event.location {
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
        KeyLocation::Standard => Location::Standard,
    }
}

fn code(event: &KeyEvent) -> Code {
    let PhysicalKey::Code(key) = event.physical_key else { return Code::Unidentified };
    // These physical codes are shared by the W3C UI Events definitions and winit.
    match key {
        KeyCode::KeyA => Code::KeyA,
        KeyCode::KeyB => Code::KeyB,
        KeyCode::KeyC => Code::KeyC,
        KeyCode::KeyD => Code::KeyD,
        KeyCode::KeyE => Code::KeyE,
        KeyCode::KeyF => Code::KeyF,
        KeyCode::KeyG => Code::KeyG,
        KeyCode::KeyH => Code::KeyH,
        KeyCode::KeyI => Code::KeyI,
        KeyCode::KeyJ => Code::KeyJ,
        KeyCode::KeyK => Code::KeyK,
        KeyCode::KeyL => Code::KeyL,
        KeyCode::KeyM => Code::KeyM,
        KeyCode::KeyN => Code::KeyN,
        KeyCode::KeyO => Code::KeyO,
        KeyCode::KeyP => Code::KeyP,
        KeyCode::KeyQ => Code::KeyQ,
        KeyCode::KeyR => Code::KeyR,
        KeyCode::KeyS => Code::KeyS,
        KeyCode::KeyT => Code::KeyT,
        KeyCode::KeyU => Code::KeyU,
        KeyCode::KeyV => Code::KeyV,
        KeyCode::KeyW => Code::KeyW,
        KeyCode::KeyX => Code::KeyX,
        KeyCode::KeyY => Code::KeyY,
        KeyCode::KeyZ => Code::KeyZ,
        KeyCode::Digit0 => Code::Digit0,
        KeyCode::Digit1 => Code::Digit1,
        KeyCode::Digit2 => Code::Digit2,
        KeyCode::Digit3 => Code::Digit3,
        KeyCode::Digit4 => Code::Digit4,
        KeyCode::Digit5 => Code::Digit5,
        KeyCode::Digit6 => Code::Digit6,
        KeyCode::Digit7 => Code::Digit7,
        KeyCode::Digit8 => Code::Digit8,
        KeyCode::Digit9 => Code::Digit9,
        KeyCode::F1 => Code::F1,
        KeyCode::F2 => Code::F2,
        KeyCode::F3 => Code::F3,
        KeyCode::F4 => Code::F4,
        KeyCode::F5 => Code::F5,
        KeyCode::F6 => Code::F6,
        KeyCode::F7 => Code::F7,
        KeyCode::F8 => Code::F8,
        KeyCode::F9 => Code::F9,
        KeyCode::F10 => Code::F10,
        KeyCode::F11 => Code::F11,
        KeyCode::F12 => Code::F12,
        KeyCode::Enter => Code::Enter,
        KeyCode::Tab => Code::Tab,
        KeyCode::Escape => Code::Escape,
        KeyCode::Backspace => Code::Backspace,
        KeyCode::Delete => Code::Delete,
        KeyCode::Insert => Code::Insert,
        KeyCode::ArrowLeft => Code::ArrowLeft,
        KeyCode::ArrowRight => Code::ArrowRight,
        KeyCode::ArrowUp => Code::ArrowUp,
        KeyCode::ArrowDown => Code::ArrowDown,
        KeyCode::Home => Code::Home,
        KeyCode::End => Code::End,
        KeyCode::PageUp => Code::PageUp,
        KeyCode::PageDown => Code::PageDown,
        KeyCode::Space => Code::Space,
        KeyCode::ShiftLeft => Code::ShiftLeft,
        KeyCode::ShiftRight => Code::ShiftRight,
        KeyCode::ControlLeft => Code::ControlLeft,
        KeyCode::ControlRight => Code::ControlRight,
        KeyCode::AltLeft => Code::AltLeft,
        KeyCode::AltRight => Code::AltRight,
        KeyCode::Comma => Code::Comma,
        KeyCode::Period => Code::Period,
        KeyCode::Slash => Code::Slash,
        KeyCode::Backslash => Code::Backslash,
        KeyCode::Semicolon => Code::Semicolon,
        KeyCode::Quote => Code::Quote,
        KeyCode::Backquote => Code::Backquote,
        KeyCode::Minus => Code::Minus,
        KeyCode::Equal => Code::Equal,
        KeyCode::BracketLeft => Code::BracketLeft,
        KeyCode::BracketRight => Code::BracketRight,
        KeyCode::CapsLock => Code::CapsLock,
        KeyCode::NumpadEnter => Code::NumpadEnter,
        KeyCode::SuperLeft => Code::MetaLeft,
        KeyCode::SuperRight => Code::MetaRight,
        _ => Code::Unidentified,
    }
}
