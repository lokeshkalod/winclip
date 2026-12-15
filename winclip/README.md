# winclip

A lightweight, pure-Rust Linux clipboard history manager designed to look and work like Windows 11's `Win + V` clipboard popup.

## Features
- **Windows-style floating popup**: Borderless rounded card UI with dark/light theme support, "Clear all" pill button, and auto-close on focus loss.
- **Text & Image history**: Stores up to 25 recent unpinned items plus unlimited pinned items, persisted at `~/.local/share/winclip/history.json`.
- **Pinning & Management**: Pin important snippets (`Ctrl+P` or pin button) so they survive "Clear all" and reboots; delete individual items (`Del`).
- **Keyboard-first**: Navigate with `↑` / `↓`, press `Enter` to copy & close, `/` to search, and `Esc` to dismiss.
- **X11 & Wayland**: Works on both X11 and Wayland via `arboard` and `eframe`/`egui`.
- **Lightweight**: Background daemon uses ~2–3 MB RAM with no Electron/GTK/Qt runtime overhead.

## Build & Install

```bash
cargo build --release
sudo cp target/release/winclip /usr/local/bin/winclip
```

## Run the Background Daemon

Start it manually:
```bash
winclip daemon &
```

Or create a systemd user service at `~/.config/systemd/user/winclip.service`:
```ini
[Unit]
Description=winclip Clipboard History Daemon
After=graphical-session.target

[Service]
ExecStart=/usr/local/bin/winclip daemon
Restart=on-failure

[Install]
WantedBy=graphical-session.target
```

Enable and start it:
```bash
systemctl --user enable --now winclip.service
```

## Bind `Super + V` (Like Windows `Win + V`)

- **GNOME**: Settings → Keyboard → View and Customize Shortcuts → Custom Shortcuts → Add `winclip` bound to `Super+V`.
- **KDE Plasma**: System Settings → Shortcuts → Custom Shortcuts → Add Command `/usr/local/bin/winclip` bound to `Meta+V`.
- **Hyprland**: Add `bind = SUPER, V, exec, winclip` to `~/.config/hypr/hyprland.conf`.
- **Sway / i3**: Add `bindsym $mod+v exec winclip` to your config.
