# voice-ptt

Локальный голосовой ввод для Linux
текст распознаётся прямо на устройстве моделью **GigaAM v4** и вставляется в активное поле.

Статус: ранняя разработка. Работает ядро (демон, ввод, запись, распознавание, печать),
GUI и часть бэкендов ещё в планах.
## Что уже есть

- демон + CLI + IPC через Unix-сокет;
- GUI на Slint: статус, модель, триггеры, микрофон, тест вывода;
- конфиг в одном TOML, общий для GUI, nvim и скриптов;
- ввод через `/dev/input` (evdev): комбинации кнопок мыши и клавиш;
- запись с микрофона по требованию: поток открывается на первое нажатие, хранится
  pre-roll 300 мс, закрывается после паузы;
- распознавание GigaAM v4 (ONNX Runtime, int8, 2 потока, ~0.1 с на 6 с речи);
- вставка текста виртуальной клавиатурой Wayland (произвольный Unicode, раскладка не важна);
- кэш моделей в `~/.cache/voice-ptt`, скачивание с проверкой sha256.

![Окно настроек](docs/screenshot.png)

В планах: вставка через клипборд, эксклюзивные хоткеи Hyprland, бипы, бэкенды для
GNOME/KDE.

## Дисклеймер

Этот проект был написан с использованием ИИ-инструментов, так что возможны баги!

## Требования

- Linux, Wayland-композитор с `zwp_virtual_keyboard_manager_v1` (Hyprland, Sway, niri и
  другие wlroots-композиторы) для режима печати;
- доступ на чтение `/dev/input/event*` (udev-правило ниже);
- Rust для сборки;
- ~400 МБ ОЗУ с загруженной моделью, 247 МБ на диске под модель.

## Сборка

```sh
cargo build --release
```

ONNX Runtime скачивается при сборке и линкуется статически. 

## Установка

Из Github релизов

Альтернативный вариант: `./install.sh` (или `sudo ./install.sh`, чтобы сразу поставить udev-правило).
Что делает скрипт:

1. Бинарник:

```sh
install -Dm755 target/release/voice-ptt ~/.local/bin/voice-ptt
```

2. Доступ к устройствам ввода:

```sh
sudo install -m644 packaging/70-voice-ptt.rules /etc/udev/rules.d/
sudo udevadm control --reload
sudo udevadm trigger --subsystem-match=input
```

Правило выдаёт ACL активной сессии (`TAG+=uaccess`), а не всем пользователям. Демон
читает только настроенные триггеры, остальные события игнорирует.

3. Предобработчик модели (446 КБ) рядом с бинарником:

```sh
install -Dm644 assets/gigaam_v4_conv.onnx ~/.local/share/voice-ptt/gigaam_v4_conv.onnx
```

4. Модель:

```sh
voice-ptt models download gigaam-v4-e2e-ctc-int8
```

Файлы кладутся в `~/.cache/voice-ptt/models/`. Путь можно переопределить в конфиге.

5. Запуск:

```sh
voice-ptt daemon
```

Автозапуск: проще всего `exec-once = voice-ptt daemon` в конфиге Hyprland. Есть и
systemd user unit (`packaging/voice-ptt.service`), но ему нужен `WAYLAND_DISPLAY` в
окружении — импортируй его в user manager или задай в unit.

## Конфиг

Создаётся при первом запуске: `~/.config/voice-ptt/config.toml`.

```toml
[model]
id = "gigaam-v4-e2e-ctc-int8"
# path = "/path/to/model-dir"   # свой набор файлов: model.onnx, vocab.txt
threads = 2
keep_loaded = true

[input]
backend = "auto"                # auto | evdev | hyprland | portal
triggers = ["mouse:side", "mouse:extra"]   # удерживаются одновременно

[output]
method = "type"                 # auto | type | paste
send_enter = false              # нажать Enter после вставки текста

[audio]
device = "default"              # часть имени устройства или "default"
sample_rate = 16000
preroll_ms = 300
keep_warm_ms = 1500

[ui]
beep = true
```

Триггеры: `mouse:left|right|middle|side|extra|back|forward|task` или `key:F13`,
`key:Insert`, `key:183` (код evdev). Комбинация — просто несколько триггеров:
`["key:LeftCtrl", "key:LeftShift", "key:F13"]` или
`["mouse:side", "mouse:extra"]`. Модификаторы: `LeftCtrl/RightCtrl`,
`LeftShift/RightShift`, `LeftAlt/RightAlt`, `LeftMeta/RightMeta`.

## Команды

```
voice-ptt daemon            запустить демон
voice-ptt gui               окно настроек
voice-ptt status            состояние, последний текст, ошибки
voice-ptt reload            перечитать конфиг
voice-ptt capture           захватить следующее нажатие (напечатает триггер)
voice-ptt type "текст"      вставить текст
voice-ptt test-asr file.wav распознать WAV (16 кГц, моно)
voice-ptt models list       модели и их состояние
voice-ptt devices            устройства ввода, доступные демону
voice-ptt models download <id>
voice-ptt paths             пути конфига, кэша, сокета
```

Для биндов в Hyprland:

```lua
hl.bind("mouse:275", hl.dsp.exec_cmd("voice-ptt ptt down --trigger side"))
hl.bind("mouse:275", hl.dsp.exec_cmd("voice-ptt ptt up --trigger side"), { release = true })
hl.bind("mouse:276", hl.dsp.exec_cmd("voice-ptt ptt down --trigger extra"))
hl.bind("mouse:276", hl.dsp.exec_cmd("voice-ptt ptt up --trigger extra"), { release = true })
```

## GUI

`voice-ptt gui` открывает окно настроек: модель и загрузка, комбинация с записью одним
индикатором (клавиши и кнопки мыши), режим вывода, опция «Нажимать Enter после вставки»
(по умолчанию выключена), микрофон с тестом, статус демона.
Кнопка «Сохранить» пишет тот же TOML; демон сам подхватывает изменения файла с диска.
Если демон не запущен, его можно поднять кнопкой.

## Как это работает

```
мышь/клавиатура ──evdev──► демон ──ring buffer──► GigaAM v4 (ONNX)
                              │                        │
                              └── IPC ◄── CLI/GUI      ▼
                                              виртуальная клавиатура Wayland
```

Подробности архитектуры и исследований — в [DESIGN.md](DESIGN.md), план — в
[PLAN.md](PLAN.md).

## Если не работает захват

Демон читает `/dev/input` напрямую, поэтому нужен доступ:

```sh
voice-ptt devices                 # список устройств, которые видит демон
```

Если список пуст — поставь udev-правило (демон подхватит устройства в течение пары
секунд, перезапуск не нужен):

```sh
sudo install -m644 packaging/70-voice-ptt.rules /etc/udev/rules.d/
sudo udevadm control --reload
sudo udevadm trigger --subsystem-match=input
```

Проверить ACL: `getfacl /dev/input/event*`. Альтернатива — `sudo usermod -aG input $USER`
и перелогиниться. Затем `voice-ptt capture`: нажми комбинацию, отпусти — команда
напечатает её.

## Сборка пакетов

```sh
./scripts/build.sh      # release-бинарник
./scripts/package.sh    # tar.gz, tar.xz, .deb, .rpm в dist/
```

`package.sh` собирает:

- `dist/voice-ptt-<версия>-<арх>.tar.gz` и `.tar.xz` — обычные архивы: распаковать
  и запустить `./install.sh` (поставит в `~/.local`, udev-правило подскажет);
- `dist/voice-ptt_<версия>_<арх>.deb` — ставится в `/usr`, udev-правило
  перезагружается в postinst;
- `dist/voice-ptt-<версия>-1.<арх>.rpm` — то же для Fedora/RHEL (нужен `rpmbuild`);
- `dist/voice-ptt-<версия>-1-<арх>.pkg.tar.xz` — пакет для Arch/pacman (нужен `makepkg`).

Пакеты ставят бинарник в `/usr/bin`, ассеты в `/usr/share/voice-ptt`, desktop-файл,
udev-правило и systemd user unit.

### Arch Linux

`scripts/package.sh` сам вызывает `makepkg`, если он есть. Можно и отдельно:

```sh
./scripts/package.sh
./scripts/package-arch.sh
sudo pacman -U dist/voice-ptt-0.1.0-1-x86_64.pkg.tar.xz
```

Обычный `.tar.xz` из `dist/` — не пакет pacman; для установки нужен файл
`.pkg.tar.xz` (или `.pkg.tar.zst`, если поменять `PKGEXT` в
`packaging/arch/PKGBUILD.in`). Пакет ставит udev-правило и перезагружает его
в `post_install`.

### Bazzite / Fedora Atomic

RPM собирается в классическом формате v4 (SVR4 cpio, xz) с бинарником под
glibc 2.39 — это читается rpm-ostree на Fedora 42/43. RPM v6 (`07070X` payload)
libarchive в rpm-ostree не понимает. Сначала проверь контрольную сумму:

```sh
cd dist
sha256sum -c SHA256SUMS --ignore-missing
```

Затем установи (лучше скопировать в `/var/tmp`, чтобы не мешали пробелы и
кириллица в пути):

```sh
cp voice-ptt-0.1.0-4.x86_64.rpm /var/tmp/
sudo rpm-ostree install /var/tmp/voice-ptt-0.1.0-4.x86_64.rpm
```

Если `rpm-ostree` всё ещё ругается на формат, можно поставить без layering —
обычным tar-архивом в `~/.local`:

```sh
tar -xzf voice-ptt-0.1.0-x86_64.tar.gz
cd voice-ptt-0.1.0
./install.sh
```

Доступ к `/dev/input` всё равно потребует udev-правило (команда будет в выводе
`install.sh`).

### Портативная сборка

Если нужно запускать на дистрибутиве со старой glibc, собери бинарник через Zig:

```sh
./scripts/build-portable.sh
VOICE_PTT_BIN=target/x86_64-unknown-linux-gnu/release/voice-ptt ./scripts/package.sh
```

Нужны `zig` и `cargo-zigbuild`; целевая glibc — 2.39.

## Разработка

```sh
cargo test
cargo build
```

Модули: `config` (TOML), `ipc` (сокет), `daemon::input` (evdev), `daemon::recorder`
(cpal), `daemon::asr` (ort), `daemon::output` (Wayland).

## Лицензия

Код — MIT. Веса GigaAM v4 — MIT (см. `istupakov/gigaam-v4-onnx` на Hugging Face).
