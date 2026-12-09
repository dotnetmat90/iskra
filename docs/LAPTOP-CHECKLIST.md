# Laptop checklist (ASUS Vivobook and other laptops)

Run this on a real laptop after installing Iskra Linux (onto an **external USB disk** first, with
Secure Boot off: ASUS: F2 → Security → Secure Boot Control → Disabled). It extends the GPU list in
[GPU.md](GPU.md) ("Checklist for real PCs"). Tick each line, and write down what failed.

## 1. The GPU list
Do every step of "Checklist for real PCs" in docs/GPU.md that fits the machine (every PC, plus the
AMD, NVIDIA or hybrid items). On a hybrid laptop, steps 15–18 matter most.

## 2. Network
- [ ] COSMIC Settings → Wi-Fi: join a WPA2 network. It gets an address and a page loads in Chromium.
- [ ] Suspend, resume: Wi-Fi reconnects on its own within about 15 s.
- [ ] Bluetooth: pair a mouse or headphones (if the laptop has Bluetooth).

## 3. Keys
- [ ] Brightness up and down change the screen in steps of 5%. Holding the down key stops at 1%,
      and the screen never goes black.
- [ ] Keyboard backlight key (if it has one).
- [ ] Volume up, volume down, mute.
- [ ] Mic mute (the LED follows, if the laptop has one).

## 4. Touchpad
- [ ] Tap to click works without pressing.
- [ ] Two-finger scroll works, and the direction is natural (content follows the fingers, as on Windows).
- [ ] Palm rejection: type a paragraph with the palms resting. The pointer doesn't jump.
- [ ] Right click (two-finger tap or the bottom-right corner).

## 5. Battery and power
- [ ] The tray shows the battery % and it falls on battery.
- [ ] The estimate (time remaining) is plausible.
- [ ] At 10% or less a warning appears once, and the number turns red.
- [ ] The USB-C charger: plug it in, the tray shows charging. Try a second charger if you have one.
- [ ] Close the lid: the laptop suspends. Open it: it resumes to the lock screen, and apps survive.
- [ ] Hub → power menu → Sleep does the same.
- [ ] Leave it alone: the screen dims and turns off (5 min on battery, 10 on AC).
- [ ] Suspend drain over 8 h: note the battery % before and after (`cat /sys/class/power_supply/BAT*/capacity`).

## 6. Screen
- [ ] HiDPI on the 2.8K OLED: text is sharp and the size is readable at 150% (or the default scale).
      Note the scale chosen.
- [ ] HDMI out: connect a monitor. On a hybrid laptop the port is often wired to the dGPU.
- [ ] The clock in the panel shows local time, and DST-correct for your zone.

## 7. Camera and sound
- [ ] Webcam: open Chromium on a WebRTC test page (cheese is not Rust, so we don't ship it).
- [ ] Internal speakers play sound. Headphone jack mutes the speakers.
- [ ] Internal microphone: record in a WebRTC test page, and the level moves.

## 8. When something fails, collect
```sh
journalctl -b > journal.txt
iskra-hw detect
lspci -nnk
dmesg | tail -200
```
Add what you did, and what you expected. Copy the files to a USB stick.
