mod protocol {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/virtual-keyboard-unstable-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("protocols/virtual-keyboard-unstable-v1.xml");
}

use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::ffi::CString;
use std::io::Write;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};

use self::protocol::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use self::protocol::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;

pub struct VirtualKeyboard;

impl VirtualKeyboard {
    pub fn new() -> Result<Self> {
        let connection = Connection::connect_to_env().context("нет соединения с Wayland")?;
        let mut queue = connection.new_event_queue();
        let qh = queue.handle();
        let _registry = connection.display().get_registry(&qh, ());
        let mut state = State::default();
        queue.roundtrip(&mut state)?;
        queue.roundtrip(&mut state)?;
        if state.seat.is_none() {
            bail!("в композиторе нет wl_seat");
        }
        if state.manager.is_none() {
            bail!("композитор не поддерживает zwp_virtual_keyboard_manager_v1");
        }
        Ok(Self)
    }
}

impl super::TextOutput for VirtualKeyboard {
    fn name(&self) -> &'static str {
        "wayland-virtual-keyboard"
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        type_text(text)
    }
}

#[derive(Default)]
struct State {
    seat: Option<wl_seat::WlSeat>,
    manager: Option<ZwpVirtualKeyboardManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _connection: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_seat" => {
                    let seat: wl_seat::WlSeat = registry.bind(name, version.min(9), qh, ());
                    state.seat = Some(seat);
                }
                "zwp_virtual_keyboard_manager_v1" => {
                    let manager: ZwpVirtualKeyboardManagerV1 =
                        registry.bind(name, version.min(1), qh, ());
                    state.manager = Some(manager);
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _state: &mut Self,
        _seat: &wl_seat::WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _connection: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for State {
    fn event(
        _state: &mut Self,
        _manager: &ZwpVirtualKeyboardManagerV1,
        _event: protocol::zwp_virtual_keyboard_manager_v1::Event,
        _data: &(),
        _connection: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, ()> for State {
    fn event(
        _state: &mut Self,
        _keyboard: &ZwpVirtualKeyboardV1,
        _event: protocol::zwp_virtual_keyboard_v1::Event,
        _data: &(),
        _connection: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

fn type_text(text: &str) -> Result<()> {
    let text = sanitize(text);
    if text.is_empty() {
        return Ok(());
    }

    let connection = Connection::connect_to_env().context("нет соединения с Wayland")?;
    let mut queue = connection.new_event_queue();
    let qh = queue.handle();
    let _registry = connection.display().get_registry(&qh, ());
    let mut state = State::default();
    queue.roundtrip(&mut state)?;
    queue.roundtrip(&mut state)?;

    let seat = state.seat.clone().context("в композиторе нет wl_seat")?;
    let manager = state
        .manager
        .clone()
        .context("композитор не поддерживает zwp_virtual_keyboard_manager_v1")?;

    let keyboard = manager.create_virtual_keyboard(&seat, &qh, ());
    for chunk in chunk_by_unique(text.chars().collect()) {
        let layout = Layout::new(&chunk);
        upload_keymap(&keyboard, &layout, &connection, &mut queue, &mut state)?;
        for ch in &chunk {
            let code = layout.codes[ch];
            keyboard.key(0, code, 1);
            keyboard.key(0, code, 0);
            connection.flush()?;
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    keyboard.destroy();
    connection.flush()?;
    Ok(())
}

struct Layout {
    keymap: String,
    codes: HashMap<char, u32>,
}

impl Layout {
    fn new(chars: &[char]) -> Self {
        let mut codes = HashMap::new();
        let mut definitions = String::new();
        let mut keycodes = String::new();
        // Коды ниже 256 пересекаются с медиа/функциональными клавишами в раскладке
        // Hyprland, и бинды композитора срабатывают на них. 300+ не имеют физического
        // смысла: бинды молчат, а клиенты получают наш keymap.
        let mut next_code = 300u32;
        for ch in chars {
            if codes.contains_key(ch) {
                continue;
            }
            let xkb_code = next_code;
            next_code += 1;
            codes.insert(*ch, xkb_code - 8);
            keycodes.push_str(&format!(" <K{xkb_code}> = {xkb_code};"));
            definitions.push_str(&format!(
                "    key <K{xkb_code}> {{ [ 0x{:X} ] }};\n",
                keysym(*ch)
            ));
        }
        let keymap = format!(
            "xkb_keymap {{\n  xkb_keycodes \"vk\" {{ minimum = 8; maximum = 400;{keycodes} }};\n  xkb_types \"vk\" {{ include \"complete\" }};\n  xkb_compatibility \"vk\" {{ include \"complete\" }};\n  xkb_symbols \"vk\" {{\n{definitions}  }};\n}};\n"
        );
        Self { keymap, codes }
    }
}

fn keysym(ch: char) -> u32 {
    match ch {
        '\n' => 0xFF0D,
        '\t' => 0xFF09,
        other => {
            let code = other as u32;
            if code < 0x100 {
                code
            } else {
                0x0100_0000 | code
            }
        }
    }
}

fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect()
}

fn chunk_by_unique(chars: Vec<char>) -> Vec<Vec<char>> {
    const MAX_UNIQUE: usize = 56;
    let mut chunks = Vec::new();
    let mut current = Vec::new();
    let mut unique: Vec<char> = Vec::new();
    for ch in chars {
        if !unique.contains(&ch) {
            if unique.len() == MAX_UNIQUE {
                chunks.push(std::mem::take(&mut current));
                unique.clear();
            }
            unique.push(ch);
        }
        current.push(ch);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn upload_keymap(
    keyboard: &ZwpVirtualKeyboardV1,
    layout: &Layout,
    connection: &Connection,
    queue: &mut EventQueue<State>,
    state: &mut State,
) -> Result<()> {
    let name = CString::new("voice-ptt-keymap")?;
    let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        bail!("memfd_create: {}", std::io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut file = std::fs::File::from(fd);
    file.write_all(layout.keymap.as_bytes())?;
    file.write_all(b"\0")?;
    let size = layout.keymap.len() as u32 + 1;
    let fd = file.as_fd();
    keyboard.keymap(1, fd, size);
    connection.flush()?;
    queue.roundtrip(state)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_keysyms() {
        assert_eq!(keysym('a'), 0x61);
        assert_eq!(keysym(' '), 0x20);
        assert_eq!(keysym('П'), 0x100041F);
        assert_eq!(keysym('\n'), 0xFF0D);
        assert_eq!(keysym('\t'), 0xFF09);
    }

    #[test]
    fn chunks_by_unique_characters() {
        let text: Vec<char> = (0..100)
            .map(|index| char::from_u32(0x0430 + index).unwrap())
            .collect();
        let chunks = chunk_by_unique(text);
        assert_eq!(chunks.len(), 2);
        assert!(chunks.iter().all(|chunk| {
            let unique: std::collections::HashSet<char> = chunk.iter().copied().collect();
            unique.len() <= 56
        }));
    }

    #[test]
    fn layout_uses_valid_keycodes() {
        let layout = Layout::new(&['П', 'р', 'и']);
        for code in layout.codes.values() {
            assert!((292..=347).contains(code), "evdev code {code}");
            assert!(*code >= 292);
        }
        assert!(layout.keymap.contains("<K300> = 300;"));
        assert!(layout.keymap.contains("0x100041F"));
        assert!(layout.keymap.contains("maximum = 400"));
    }
}
