//! iskra-vmm-linux: boot a Linux kernel in a VM on Iskra's hypervisor (hypervisor step 7).
//!
//! A deliberately small VMM: 64-bit Linux boot protocol (bzImage + initramfs), 256 MiB of RAM by
//! default (`--ram MIB`), CPUID passthrough minus what it cannot provide, an 8250/16450 serial port
//! wired to this terminal (input and output, with interrupts), two cascaded 8259 PICs and an 8254
//! PIT for the timer, CMOS clock registers, an i8042 PS/2 controller with keyboard and mouse plus
//! VMware's absolute-pointer backdoor (Linux's vmmouse driver), and "nothing here" (0xFF) for
//! every other port. No PCI, no ACPI, no local APIC: the kernel command line tells Linux not to
//! look for them. Must run as root.
//!
//! The default initramfs starts a BusyBox shell on the serial console; type `exit` to power the
//! VM off. Input can also be piped in, e.g. `printf 'uname -a\nexit\n' | iskra-vmm-linux`.
//!
//! `--pass BB:DD.F` gives the guest a host PCI device (hypervisor step 8): the kernel points the
//! device's DMA at guest RAM through the AMD IOMMU and maps its I/O ports and memory BARs into the
//! guest at their host addresses; this VMM
//! shows it to Linux as 00:01.0 behind an emulated host bridge (PCI config mechanism #1, config
//! reads and writes proxied to the real device, MSI and MSI-X capabilities unlinked so Linux uses
//! legacy INTx), and
//! forwards its interrupt line as guest IRQ 5.
//!
//! Display: a 1024x768 32-bit linear framebuffer above RAM, described to Linux in the boot
//! parameters (screen_info), so Linux's simpledrm and framebuffer console draw into it; a thread
//! copies it into an Iskra window, up to 60 times a second. Keys, pointer, buttons and wheel in that
//! window go to the guest's PS/2 keyboard and (absolute) mouse. Without a desktop it stays headless.
//!
//! `--chromium` boots the Chromium guest instead (Alpine, Xorg, Chromium full screen on the VM
//! display; /usr/share/iskra-vmm/initramfs-chromium.img, 2 GiB of RAM). Add
//! `iskra.url=https://...` as an extra kernel argument to open another page.
//!
//! Virtio devices (virtio.rs, net.rs): network with a user-mode NAT at 00:02.0 (`--no-net` to
//! leave it out), entropy at 00:03.0, and up to two disk images at 00:04.0 and 00:05.0 with
//! `--disk FILE` (or `--disk-ro FILE`, which the guest cannot write to).
//!
//! SMP: `--cpus N` (1-16; `--chromium` defaults to up to 4, one fewer than the host has) runs
//! one thread per vCPU, each with an x2APIC (apic.rs), the others started by Linux with INIT/SIPI
//! from the MP table. Devices and their interrupts stay with vCPU 0 (8259s, no IOAPIC).
//!
//! `--headless` has no screen (no window, no framebuffer) and puts the initramfs right after the
//! kernel, so a small guest needs little RAM: the driver VM (docs/DRIVER-VM.md).
//!
//! `--connect PORT=SOCKET` and `--listen PORT=SOCKET` share one port between two VMs through a Unix
//! socket (net.rs): Chromium's VM reaches the dev VM's port 8080 this way (docs/DEV-VM.md).
//!
//! Usage: iskra-vmm-linux [--ram MIB] [--cpus N] [--chromium] [--headless] [--disk FILE]
//!        [--disk-ro FILE] [--connect PORT=SOCKET] [--listen PORT=SOCKET] [--no-net]
//!        [--pass BB:DD.F] [bzImage] [initramfs] [extra kernel arguments...]

use std::{
    arch::x86_64::{__cpuid_count, _rdtsc},
    collections::VecDeque,
    env,
    fs::{self, File},
    io::{self, Read, Write},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver},
        Arc, Condvar, Mutex,
    },
    thread::{self, sleep},
    time::{Duration, Instant},
};

use iskra_vmm::{
    apic::{self, Ipi, Lapic, Start},
    net::{Ports, VirtioNet},
    virtio::{Block, Entropy, VirtioPci},
    EXIT_CPUID, EXIT_HLT, EXIT_INTR, EXIT_IO, EXIT_MSR, EXIT_NPF, EXIT_SHUTDOWN, EXIT_VMMCALL, EXIT_XSETBV,
    RFLAGS_IF, Regs, Seg, Vm,
};

/// Default guest RAM; `--ram MIB` changes it (up to just below the framebuffer).
const RAM_DEFAULT_MIB: u64 = 256;
// Guest-physical layout (below 1 MiB, inside RAM).
const GDT_AT: u64 = 0x6000;
const BOOT_PARAMS_AT: u64 = 0x7000;
const PAGE_TABLES_AT: u64 = 0x9000; // PML4, PDPT, PD (identity map of the first 1 GiB)
const CMDLINE_AT: u64 = 0x20000;
/// Lowest initramfs address; it goes higher when the decompressed kernel reaches past it.
const INITRD_MIN: u64 = 96 << 20;
// Framebuffer: guest-physical, above RAM (not in the e820 map), XRGB8888.
const FB_AT: u64 = 0xD000_0000;
/// Framebuffer size, chosen at start to fit the desktop (`pick_fb_size`); 1024x768 without one.
static FB_SIZE: std::sync::OnceLock<(usize, usize)> = std::sync::OnceLock::new();
fn fb_w() -> usize {
    FB_SIZE.get().map_or(1024, |s| s.0)
}
fn fb_h() -> usize {
    FB_SIZE.get().map_or(768, |s| s.1)
}

/// The guest screen: the desktop minus room for the window header and the panel, at most
/// 1920x1200, at least 800x600.
fn pick_fb_size() -> (usize, usize) {
    match orbclient::get_display_size() {
        Ok((w, h)) => {
            let w = (w as usize).saturating_sub(100).clamp(800, 1920) & !7;
            let h = (h as usize).saturating_sub(34 + 110).clamp(600, 1200) & !1;
            (w, h)
        }
        Err(_) => (1024, 768),
    }
}

const CMDLINE: &str = "console=tty0 console=ttyS0 earlyprintk=serial,ttyS0,115200 rdinit=/init \
    nolapic noapic acpi=off pci=off nosmp nokaslr hpet=disable \
    tsc=reliable no_timer_check lpj=4000000 \
    i8042.nopnp mitigations=off nopti panic=-1";

const DISK_IRQS: [u8; 2] = [9, 5];

const PIT_HZ: f64 = 1_193_182.0;
/// MP floating pointer and configuration table (SMP), in the BIOS area Linux scans.
const MP_TABLE_AT: u32 = 0xF_0000;
/// The host TSC rate (measured at start), for timer arithmetic.
static TSC_KHZ: AtomicU64 = AtomicU64::new(0);

/// Since the VMM started, for "[12.3 s]" in its log.
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
fn since_start() -> f32 {
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f32()
}

fn main() -> io::Result<()> {
    since_start();
    let mut args: Vec<String> = env::args().collect();
    let pass = match args.iter().position(|a| a == "--pass") {
        Some(i) if i + 1 < args.len() => {
            let bdf = parse_bdf(&args[i + 1])
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "--pass wants BB:DD.F"))?;
            args.drain(i..i + 2);
            Some(bdf)
        }
        _ => None,
    };
    let mut ram_mib = None;
    if let Some(i) = args.iter().position(|a| a == "--ram") {
        let v = args.get(i + 1).and_then(|v| v.parse::<u64>().ok());
        ram_mib = Some(v.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "--ram wants MiB"))?);
        args.drain(i..i + 2);
    }
    let mut cpus_arg = None;
    if let Some(i) = args.iter().position(|a| a == "--cpus") {
        let v = args.get(i + 1).and_then(|v| v.parse::<u32>().ok()).filter(|n| (1..=16).contains(n));
        cpus_arg = Some(v.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "--cpus wants 1-16"))?);
        args.drain(i..i + 2);
    }
    let usage = |what: &str| io::Error::new(io::ErrorKind::InvalidInput, what.to_string());
    // --disk PATH and --disk-ro PATH (which the guest cannot write to): vda, vdb in this order.
    let mut disks = Vec::new();
    while let Some(i) = args.iter().position(|a| a == "--disk" || a == "--disk-ro") {
        let path = args.get(i + 1).cloned().ok_or_else(|| usage("--disk wants a path"))?;
        disks.push((path, args[i] == "--disk-ro"));
        args.drain(i..i + 2);
    }
    if disks.len() > DISK_IRQS.len() {
        return Err(usage("at most two disks"));
    }
    if disks.len() > 1 && pass.is_some() {
        return Err(usage("--pass needs the second disk's interrupt (IRQ 5)"));
    }
    // Ports shared with another VM through a Unix socket (net.rs): --connect PORT=SOCKET leads
    // from the guest's gateway to the socket, --listen PORT=SOCKET from the socket to the guest.
    let mut ports = Ports::default();
    while let Some(i) = args.iter().position(|a| a == "--connect" || a == "--listen") {
        let value = args.get(i + 1).and_then(|v| v.split_once('='));
        let (port, socket) = value
            .and_then(|(port, socket)| Some((port.parse::<u16>().ok()?, socket)))
            .ok_or_else(|| usage("--connect and --listen want PORT=SOCKET"))?;
        if args[i] == "--connect" {
            ports.connect(port, socket);
        } else {
            ports.listen(port, socket)?;
        }
        args.drain(i..i + 2);
    }
    let no_net = match args.iter().position(|a| a == "--no-net") {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    };
    let chromium = match args.iter().position(|a| a == "--chromium") {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    };
    let headless = match args.iter().position(|a| a == "--headless") {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    };
    // --show-socket PATH: run hidden; each connection to PATH shows the window, and closing the
    // window hides it again. --watch-blank: exit if the guest has painted no page in time
    // (iskra-vmmd uses both, and starts the VM again).
    let watch_blank = match args.iter().position(|a| a == "--watch-blank") {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    };
    let mut show = None;
    if let Some(i) = args.iter().position(|a| a == "--show-socket") {
        let path = args
            .get(i + 1)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "--show-socket wants a path"))?;
        args.drain(i..i + 2);
        show = Some(show_requests(&path)?);
    }
    let ram = ram_mib.unwrap_or(if chromium { 2048 } else { RAM_DEFAULT_MIB }) << 20;
    // vCPUs: --cpus, else (Chromium) up to 4 but leave the host one CPU; plain Linux gets 1.
    let host_cpus = host_cpu_count();
    let ncpus = cpus_arg.unwrap_or(if chromium { host_cpus.saturating_sub(1).clamp(1, 4) } else { 1 });
    // Headless VMs get the local APIC even with one vCPU: its one-shot timer lets Linux stop the
    // periodic tick when idle (the PIT is always periodic here).
    let smp = ncpus > 1 || headless;
    if !(64 << 20..=FB_AT).contains(&ram) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "--ram: 64 MiB up to 3328 MiB"));
    }
    let default_initrd =
        if chromium { "/usr/share/iskra-vmm/initramfs-chromium.img" } else { "/usr/share/iskra-vmm/initramfs.cpio" };
    let kernel_path = args.get(1).map(String::as_str).unwrap_or("/usr/share/iskra-vmm/vmlinuz");
    let initrd_path = args.get(2).map(String::as_str).unwrap_or(default_initrd);
    let extra = args.get(3..).map(|a| a.join(" ")).unwrap_or_default();

    // Linux's own quick TSC calibration fails under emulation; measure the rate and pass it on.
    let tsc_khz = measure_tsc_khz();
    TSC_KHZ.store(tsc_khz, Ordering::Relaxed);
    let extra = if headless {
        format!("tsc_early_khz={tsc_khz} {extra}")
    } else {
        let (fw, fh) = pick_fb_size();
        let _ = FB_SIZE.set((fw, fh));
        format!("tsc_early_khz={tsc_khz} iskra.screen={fw}x{fh} {extra}")
    };

    let kernel = fs::read(kernel_path)?;
    let initrd = fs::read(initrd_path)?;
    eprintln!("[{:.1} s] kernel and initramfs read", since_start());
    let vm = Vm::new()?;
    // PCI is on for the virtio devices (and a passed-through device): configuration mechanism #1,
    // INTx only (no MSI without a local APIC).
    let mut cmdline = CMDLINE.replace("pci=off", "pci=conf1,nomsi");
    if smp {
        // Local APICs (x2APIC through MSRs, apic.rs) and several CPUs from the MP table; still no
        // IOAPIC (noapic): device interrupts stay on the 8259s and vCPU 0.
        cmdline = cmdline.replace("nolapic ", "").replace("nosmp ", "");
    }
    let entry = load_linux(&vm, ram, &kernel, &initrd, &format!("{cmdline} {extra}"), headless)?;
    eprintln!("[{:.1} s] guest memory filled", since_start());
    if smp {
        let (sig, _, _, features) = cpuid(1, 0, 0, 0, ncpus, true);
        vm.write_mem(MP_TABLE_AT as u64, &apic::mp_table(MP_TABLE_AT, ncpus, sig, features))?;
    }
    let device = pass.map(|bdf| Passthrough::new(&vm, bdf)).transpose()?;
    eprintln!(
        "[iskra-vmm-linux] {} ({} KiB) + initramfs ({} KiB), {} MiB RAM, {ncpus} vCPU{}, entry {entry:#x}",
        kernel_path,
        kernel.len() / 1024,
        initrd.len() / 1024,
        ram >> 20,
        if smp { "s" } else { "" }
    );
    // Both are in guest memory now (the Chromium one is about 270 MiB).
    drop((kernel, initrd));

    let mut regs = Regs::long64(PAGE_TABLES_AT);
    regs.seg[1].selector = 0x10; // __BOOT_CS
    let data = Seg { selector: 0x18, attrib: 0x0C93, limit: 0xFFFF_FFFF, base: 0 }; // __BOOT_DS
    for i in [0, 2, 3, 4, 5] {
        regs.seg[i] = data;
    }
    regs.seg[6] = Seg { limit: 31, base: GDT_AT, ..Default::default() };
    regs.rip = entry;
    regs.gpr[6] = BOOT_PARAMS_AT; // rsi
    vm.set_regs(&regs)?;

    // The other vCPUs (opened before any runs), and one handle that never runs, for reading guest
    // memory from other threads (the display) while vCPUs are in the guest.
    let mut vcpus = vec![Arc::new(vm)];
    for _ in 1..ncpus {
        vcpus.push(Arc::new(vcpus[0].open_vcpu()?));
    }
    let mem = Arc::new(vcpus[0].open_vcpu()?);

    let (ui_tx, ui) = mpsc::channel::<Ui>();
    let title = if chromium { "Chromium" } else { "Linux VM" };
    let fb_mem = mem.clone();
    if !headless {
        let t = thread::Builder::new().name("display".into());
        t.spawn(move || display(fb_mem, ui_tx, title, show, watch_blank))?;
    }

    // Terminal input arrives on its own thread so no vCPU ever blocks on it.
    let (input_tx, input) = mpsc::channel::<u8>();
    thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut byte = [0u8; 1];
        while let Ok(1) = stdin.read(&mut byte) {
            if input_tx.send(byte[0]).is_err() {
                break;
            }
        }
    });

    let mut m = Machine::new();
    m.device = device;
    // Virtio devices: 00:02.0 network (IRQ 11), 00:03.0 entropy (IRQ 10), 00:04.0 and 00:05.0
    // disks (IRQs 9 and 5).
    if !no_net {
        m.virtio.push(VirtioPci::new(Box::new(VirtioNet::new(ports)), 0xC000, 11));
    } else {
        m.virtio.push(VirtioPci::new(Box::new(Entropy::new()), 0xC000, 11)); // keeps slot numbering
    }
    m.virtio.push(VirtioPci::new(Box::new(Entropy::new()), 0xC040, 10));
    for (n, ((path, read_only), irq)) in disks.iter().zip(DISK_IRQS).enumerate() {
        let disk = if *read_only { Block::open_read_only(path) } else { Block::open(path) };
        match disk {
            Ok(b) => m.virtio.push(VirtioPci::new(Box::new(b), 0xC080 + 0x40 * n as u16, irq)),
            // The next disk must not take this one's name.
            Err(e) => return Err(io::Error::new(e.kind(), format!("disk {path}: {e}"))),
        }
    }
    // Nothing outside the guest can interrupt it, so nothing has to be polled while it is idle.
    let quiet = headless && no_net && m.device.is_none();
    let shared = Arc::new(Shared {
        quiet,
        headless: headless && m.device.is_none(),
        machine: Mutex::new(m),
        apics: (0..ncpus).map(|i| Mutex::new(Lapic::new(i, i == 0))).collect(),
        wake: (0..ncpus).map(|_| Condvar::new()).collect(),
        vcpus,
        ncpus,
        smp,
        ram,
        start: Instant::now(),
        exits: AtomicU64::new(0),
        stats: (0..ncpus).map(|_| [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]).collect(),
    });

    // Device and timer work every millisecond, off the vCPU threads: input, network, PIT, APIC
    // timers; a vCPU with something new to take is woken (or kicked out of the guest).
    let sh = shared.clone();
    thread::Builder::new().name("ticker".into()).spawn(move || ticker(sh, mem, input, ui))?;

    for i in 1..ncpus as usize {
        let sh = shared.clone();
        thread::Builder::new().name(format!("vcpu{i}")).spawn(move || {
            if let Err(e) = vcpu_loop(&sh, i) {
                eprintln!("\n[iskra-vmm-linux] vCPU {i}: {e}");
                std::process::exit(1);
            }
        })?;
    }
    vcpu_loop(&shared, 0)
}

/// What the vCPU threads, the ticker and the display share.
struct Shared {
    /// The emulated PC devices (8259s, PIT, UART, PS/2, PCI and virtio, passthrough).
    machine: Mutex<Machine>,
    /// One local APIC per vCPU, and a condition variable to wake its halted thread.
    apics: Vec<Mutex<Lapic>>,
    wake: Vec<Condvar>,
    vcpus: Vec<Arc<Vm>>,
    ncpus: u32,
    smp: bool,
    /// No network and no passed-through device: poll rarely while the guest is idle.
    quiet: bool,
    /// No screen, so also no input.
    headless: bool,
    ram: u64,
    start: Instant,
    exits: AtomicU64,
    /// Per vCPU, for ISKRA_VMM_DEBUG: exits, last exit code, halted (1) or not.
    stats: Vec<[AtomicU64; 3]>,
}

impl Shared {
    /// Tell vCPU `i` something is pending: wake its thread if halted, kick it if in the guest.
    fn wake(&self, i: usize) {
        if let Ok(mut a) = self.apics[i].lock() {
            a.kicked = true;
        }
        self.wake[i].notify_one();
        self.vcpus[i].kick();
    }

    /// Deliver an IPI from vCPU `from`.
    fn send_ipi(&self, from: usize, ipi: &Ipi) {
        for t in 0..self.ncpus as usize {
            let hit = match ipi.shorthand {
                1 => t == from,
                2 => true,
                3 => t != from,
                _ => self.apics[t].lock().map_or(false, |a| a.matches(ipi.logical, ipi.dest)),
            };
            if !hit {
                continue;
            }
            let notify = {
                let mut a = self.apics[t].lock().unwrap();
                match ipi.mode {
                    0 | 1 => {
                        a.raise(ipi.vector);
                        true
                    }
                    5 | 6 => a.startup(ipi),
                    _ => false, // NMI, SMI: not delivered (no NMI injection yet)
                }
            };
            if notify && t != from {
                self.wake(t);
            }
        }
    }
}

/// How long threads sleep at most while a `quiet` guest is idle.
const QUIET_POLL: Duration = Duration::from_millis(50);
/// How often an idle guest without a screen, but with a network, is looked after.
const HEADLESS_POLL: Duration = Duration::from_millis(5);

/// The device and timer thread.
fn ticker(sh: Arc<Shared>, mem: Arc<Vm>, input: Receiver<u8>, ui: Receiver<Ui>) {
    let debug = env::var_os("ISKRA_VMM_DEBUG").is_some();
    let mut next_report = Instant::now();
    let mut pit_on = true;
    loop {
        // A halted vCPU wakes for its own APIC timer (vcpu_loop), so this thread is not needed then.
        let idle = sh.headless && !pit_on && sh.stats.iter().all(|st| st[2].load(Ordering::Relaxed) == 1);
        // The guest's own traffic is handled as it leaves the guest; with a network, this delay is
        // only for what comes from outside while the guest is idle.
        sleep(match (idle, sh.quiet) {
            (true, true) => QUIET_POLL,
            (true, false) => HEADLESS_POLL,
            _ => Duration::from_millis(1),
        });
        if debug && Instant::now() >= next_report {
            next_report = Instant::now() + Duration::from_secs(5);
            for i in 0..sh.ncpus as usize {
                let st = &sh.stats[i];
                let apic = sh.apics[i].lock().unwrap().summary();
                eprintln!(
                    "[vmm] vCPU {i}: {} exits, last {:#x}, {}, {apic}",
                    st[0].load(Ordering::Relaxed),
                    st[1].load(Ordering::Relaxed),
                    if st[2].load(Ordering::Relaxed) == 1 { "halted" } else { "running" }
                );
            }
            if let Ok(m) = sh.machine.try_lock() {
                eprintln!("[vmm] pic isr {:#x}/{:#x} mask {:#x}/{:#x}", m.pic_isr, m.pic2_isr, m.pic_mask, m.pic2_mask);
            } else {
                eprintln!("[vmm] machine lock busy");
            }
        }
        let pic_pending = {
            let mut m = sh.machine.lock().unwrap();
            m.take_input(&input);
            while let Ok(event) = ui.try_recv() {
                m.ps2.ui(event);
            }
            let _ = m.poll_device();
            m.poll_virtio(&mem);
            m.tick();
            pit_on = m.next_tick.is_some() && m.pic_mask & 1 == 0;
            m.next_irq().is_some()
        };
        let now = unsafe { _rdtsc() };
        for i in 0..sh.ncpus as usize {
            let due = sh.apics[i].lock().unwrap().next_timer().is_some_and(|t| now >= t);
            if due || (i == 0 && pic_pending) {
                sh.wake(i);
            }
        }
    }
}

/// Real-mode registers for an application processor started at page `vector` (SIPI).
fn sipi_regs(vector: u8) -> Regs {
    let mut r = Regs { rflags: 0x2, cr0: 0x10, ..Default::default() };
    let data = Seg { selector: 0, attrib: 0x93, limit: 0xFFFF, base: 0 };
    for i in [0, 2, 3, 4, 5] {
        r.seg[i] = data;
    }
    r.seg[1] = Seg { selector: (vector as u16) << 8, attrib: 0x9B, limit: 0xFFFF, base: (vector as u64) << 12 };
    r.seg[6] = Seg { limit: 0xFFFF, ..Default::default() };
    r.seg[7] = Seg { attrib: 0x82, limit: 0xFFFF, ..Default::default() };
    r.seg[8] = Seg { limit: 0xFFFF, ..Default::default() };
    r.seg[9] = Seg { attrib: 0x8B, limit: 0xFFFF, ..Default::default() };
    r
}

/// Run vCPU `i` until the guest powers off (vCPU 0) or forever (the others).
fn vcpu_loop(sh: &Shared, i: usize) -> io::Result<()> {
    let vm = &sh.vcpus[i];
    if i > 0 {
        // An application processor: wait for INIT and SIPI from the guest.
        let vector = {
            let mut a = sh.apics[i].lock().unwrap();
            loop {
                if let Start::Sipi(v) = a.start {
                    a.start = Start::Running;
                    break v;
                }
                a = sh.wake[i].wait(a).unwrap();
            }
        };
        vm.set_regs(&sipi_regs(vector))?;
    }
    loop {
        // Inject an interrupt if nothing is in flight: the APIC's (timer, IPIs) first, else on
        // vCPU 0 the 8259s' (devices). Lock order: machine, then APIC.
        {
            let mut m = if i == 0 { Some(sh.machine.lock().unwrap()) } else { None };
            let mut a = sh.apics[i].lock().unwrap();
            a.check_timer(unsafe { _rdtsc() });
            a.kicked = false;
            let pic_busy = m.as_ref().is_some_and(|m| m.pic_isr != 0 || m.pic2_isr != 0);
            if !a.in_service() && !pic_busy {
                if let Some(v) = a.take_deliverable() {
                    vm.inject(v)?;
                } else if let Some(m) = m.as_mut() {
                    m.deliver(vm)?;
                }
            }
        }
        let exit = vm.run()?;
        sh.exits.fetch_add(1, Ordering::Relaxed);
        sh.stats[i][0].fetch_add(1, Ordering::Relaxed);
        sh.stats[i][1].store(exit.code, Ordering::Relaxed);
        match exit.code {
            EXIT_IO => sh.machine.lock().unwrap().io(vm, &exit)?,
            EXIT_CPUID => {
                let mut r = vm.regs()?;
                let (a, b, c, d) = cpuid(r.gpr[0] as u32, r.gpr[1] as u32, r.cr4, i as u32, sh.ncpus, sh.smp);
                r.gpr[0] = a as u64;
                r.gpr[3] = b as u64;
                r.gpr[1] = c as u64;
                r.gpr[2] = d as u64;
                r.rip += 2;
                vm.set_regs(&r)?;
            }
            EXIT_MSR => {
                // The local APIC's MSRs (SMP); other MSRs the kernel does not keep: reads 0,
                // writes ignored.
                let mut r = vm.regs()?;
                let msr = r.gpr[1] as u32;
                if exit.info1 == 0 {
                    let v = match msr {
                        // IA32_MISC_ENABLE: fast strings on (Linux gives up `rep movs` without it).
                        0x1A0 => 1,
                        _ if sh.smp => sh.apics[i].lock().unwrap().read_msr(msr).unwrap_or(0),
                        _ => 0,
                    };
                    r.gpr[0] = v & 0xFFFF_FFFF;
                    r.gpr[2] = v >> 32;
                } else if sh.smp {
                    let value = (r.gpr[2] << 32) | (r.gpr[0] & 0xFFFF_FFFF);
                    let ipi = sh.apics[i].lock().unwrap().write_msr(msr, value).flatten();
                    if let Some(ipi) = ipi {
                        sh.send_ipi(i, &ipi);
                    }
                }
                r.rip += 2;
                vm.set_regs(&r)?;
            }
            EXIT_VMMCALL => {
                // A hypercall (Linux may try KVM's): none exist, answer -KVM_ENOSYS.
                let mut r = vm.regs()?;
                r.gpr[0] = (-1000i64) as u64;
                r.rip += 3;
                vm.set_regs(&r)?;
            }
            EXIT_XSETBV => vm.set_rip(vm.regs()?.rip + 3)?, // the kernel answers XSETBV now
            EXIT_HLT => {
                let mut r = vm.regs()?;
                if r.rflags & RFLAGS_IF == 0 {
                    if i > 0 {
                        // An application processor stopped (shutdown, CPU offline): park it.
                        loop {
                            sleep(Duration::from_secs(3600));
                        }
                    }
                    let m = sh.machine.lock().unwrap();
                    eprintln!(
                        "\n[iskra-vmm-linux] guest halted with interrupts off (powered off) after {:.1} s: \
                         {} exits, {} timer ticks, {} absent-device pages",
                        sh.start.elapsed().as_secs_f64(),
                        sh.exits.load(Ordering::Relaxed),
                        m.ticks,
                        m.absent_pages
                    );
                    std::process::exit(0);
                }
                // Idle: sleep until an interrupt is pending for this vCPU (the ticker and other
                // vCPUs wake it), or its APIC timer is due.
                r.rip += 1;
                vm.set_regs(&r)?;
                // An interrupt injected but not yet delivered (Linux idles with `sti; hlt`, and the
                // HLT exits inside STI's one-instruction shadow) is still queued in the kernel: run
                // again at once so it is delivered, instead of sleeping on it.
                let (pic_pending, pic_injected) = if i == 0 {
                    let m = sh.machine.lock().unwrap();
                    (m.next_irq().is_some(), m.pic_isr != 0 || m.pic2_isr != 0)
                } else {
                    (false, false)
                };
                sh.stats[i][2].store(1, Ordering::Relaxed);
                let mut a = sh.apics[i].lock().unwrap();
                while !pic_pending && !pic_injected && !a.in_service() && !a.kicked && !a.has_pending() {
                    let now = unsafe { _rdtsc() };
                    if a.check_timer(now) {
                        break;
                    }
                    let most = if sh.headless { QUIET_POLL } else { Duration::from_millis(10) };
                    let wait = a.next_timer().map_or(most, |t| {
                        let micros = t.saturating_sub(now) as u128 * 1000 / TSC_KHZ.load(Ordering::Relaxed).max(1) as u128;
                        Duration::from_micros(micros.min(most.as_micros()) as u64)
                    });
                    a = sh.wake[i].wait_timeout(a, wait).unwrap().0;
                }
                sh.stats[i][2].store(0, Ordering::Relaxed);
            }
            EXIT_INTR => {} // a host interrupt (or a kick): the loop looks at what is pending
            EXIT_NPF => {
                // Outside RAM: hardware Linux probes for but this VMM does not have. Back the page
                // with 0xFF bytes, the PC convention for "no device here", and let it continue.
                let page = exit.info2 & !0xFFF;
                let mut m = sh.machine.lock().unwrap();
                if exit.info2 < sh.ram || m.absent_pages >= 64 {
                    let r = vm.regs()?;
                    eprintln!(
                        "\n[iskra-vmm-linux] vCPU {i}: unexpected nested page fault at {:#x} (rip {:#x})",
                        exit.info2, r.rip
                    );
                    std::process::exit(1);
                }
                m.absent_pages += 1;
                vm.write_mem(page, &[0xFF; 4096])?;
            }
            EXIT_SHUTDOWN => {
                let r = vm.regs()?;
                eprintln!("\n[iskra-vmm-linux] vCPU {i}: guest triple-faulted at rip {:#x}", r.rip);
                std::process::exit(1);
            }
            code => {
                let r = vm.regs()?;
                eprintln!(
                    "\n[iskra-vmm-linux] vCPU {i}: unhandled exit {code:#x} info1 {:#x} info2 {:#x} rip {:#x}",
                    exit.info1, exit.info2, r.rip
                );
                std::process::exit(1);
            }
        }
    }
}

/// Load a bzImage per the Linux x86 boot protocol (64-bit entry). Returns the entry address.
fn load_linux(vm: &Vm, ram: u64, kernel: &[u8], initrd: &[u8], cmdline: &str, headless: bool) -> io::Result<u64> {
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_string());
    if kernel.len() < 0x1000 || &kernel[0x202..0x206] != b"HdrS" {
        return Err(bad("not a bzImage"));
    }
    let u16_at = |o: usize| u16::from_le_bytes([kernel[o], kernel[o + 1]]);
    let u64_at = |o: usize| u64::from_le_bytes(kernel[o..o + 8].try_into().unwrap());
    if u16_at(0x206) < 0x020C || u16_at(0x236) & 1 == 0 {
        return Err(bad("kernel lacks the 64-bit boot entry (boot protocol >= 2.12, XLF_KERNEL_64)"));
    }
    let setup_sects = match kernel[0x1F1] {
        0 => 4,
        n => n as usize,
    };
    let load_at = u64_at(0x258); // pref_address
    let payload = &kernel[(setup_sects + 1) * 512..];
    // The kernel decompresses itself into load_at .. load_at + init_size; the initramfs goes
    // after that (2 MiB aligned), and must fit in RAM.
    let init_size = u32::from_le_bytes(kernel[0x260..0x264].try_into().unwrap()) as u64;
    let initrd_min = if headless { 0 } else { INITRD_MIN };
    let initrd_at = initrd_min.max((load_at + init_size).next_multiple_of(2 << 20));
    if initrd_at + initrd.len() as u64 > ram {
        return Err(bad("initramfs does not fit in guest RAM (use --ram)"));
    }

    // All of RAM is populated up front (zeros), including the legacy hole below 1 MiB that
    // Linux scans for BIOS tables.
    let zeros = vec![0u8; 1 << 20];
    for mib in 0..(ram >> 20) {
        vm.write_mem(mib << 20, &zeros)?;
    }
    vm.write_mem(load_at, payload)?;
    vm.write_mem(initrd_at, initrd)?;
    let mut cmd = cmdline.as_bytes().to_vec();
    cmd.push(0);
    vm.write_mem(CMDLINE_AT, &cmd)?;

    // GDT: null, null, 0x10 64-bit code, 0x18 data (flat).
    let gdt: [u64; 4] = [0, 0, 0x00AF_9A00_0000_FFFF, 0x00CF_9200_0000_FFFF];
    for (i, d) in gdt.iter().enumerate() {
        vm.write_mem(GDT_AT + 8 * i as u64, &d.to_le_bytes())?;
    }
    vm.identity_map_2m(PAGE_TABLES_AT, 1)?;

    // Zero page: the setup header copied from the image, then the loader's fields.
    let mut bp = vec![0u8; 4096];
    let hdr_end = 0x202 + kernel[0x201] as usize;
    bp[0x1F1..hdr_end].copy_from_slice(&kernel[0x1F1..hdr_end]);
    bp[0x210] = 0xFF; // type_of_loader: undefined
    bp[0x211] |= 0x80; // loadflags: CAN_USE_HEAP
    bp[0x218..0x21C].copy_from_slice(&(initrd_at as u32).to_le_bytes()); // ramdisk_image
    bp[0x21C..0x220].copy_from_slice(&(initrd.len() as u32).to_le_bytes()); // ramdisk_size
    bp[0x228..0x22C].copy_from_slice(&(CMDLINE_AT as u32).to_le_bytes()); // cmd_line_ptr
    // e820 map: low memory and everything from 1 MiB.
    let e820: [(u64, u64, u32); 2] = [(0, 0x9F000, 1), (1 << 20, ram - (1 << 20), 1)];
    bp[0x1E8] = e820.len() as u8;
    for (i, (addr, size, kind)) in e820.iter().enumerate() {
        let o = 0x2D0 + 20 * i;
        bp[o..o + 8].copy_from_slice(&addr.to_le_bytes());
        bp[o + 8..o + 16].copy_from_slice(&size.to_le_bytes());
        bp[o + 16..o + 20].copy_from_slice(&kind.to_le_bytes());
    }
    if !headless {
        // Framebuffer (screen_info at the start of the zero page): VIDEO_TYPE_VLFB, XRGB8888.
        vm.write_mem(FB_AT, &vec![0u8; fb_w() * fb_h() * 4])?;
        bp[0x0F] = 0x23; // orig_video_isVGA = VIDEO_TYPE_VLFB
        bp[0x12..0x14].copy_from_slice(&(fb_w() as u16).to_le_bytes()); // lfb_width
        bp[0x14..0x16].copy_from_slice(&(fb_h() as u16).to_le_bytes()); // lfb_height
        bp[0x16..0x18].copy_from_slice(&32u16.to_le_bytes()); // lfb_depth
        bp[0x18..0x1C].copy_from_slice(&(FB_AT as u32).to_le_bytes()); // lfb_base
        let size_64k = (fb_w() * fb_h() * 4).div_ceil(1 << 16) as u32; // VLFB: lfb_size in 64 KiB units
        bp[0x1C..0x20].copy_from_slice(&size_64k.to_le_bytes());
        bp[0x24..0x26].copy_from_slice(&((fb_w() * 4) as u16).to_le_bytes()); // lfb_linelength
        bp[0x26..0x2E].copy_from_slice(&[8, 16, 8, 8, 8, 0, 8, 24]); // red, green, blue, rsvd size/pos
    }
    vm.write_mem(BOOT_PARAMS_AT, &bp)?;
    Ok(load_at + 0x200) // startup_64
}

/// CMOS clock register `index` (BCD, 24-hour) for the current UTC time, so the guest's clock is
/// right from boot.
fn rtc(index: u8) -> u8 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + (month <= 2) as i64;
    let v = match index {
        0x00 => rem % 60,
        0x02 => rem / 60 % 60,
        0x04 => rem / 3600,
        0x06 => (days + 4).rem_euclid(7) as u64 + 1, // 1970-01-01 was a Thursday; Sunday = 1
        0x07 => day as u64,
        0x08 => month as u64,
        0x09 => (year % 100) as u64,
        _ => (year / 100) as u64, // 0x32: century
    };
    ((v / 10) << 4 | v % 10) as u8
}

/// CPUs Iskra runs on: Rust's `available_parallelism` reports 1 on Redox, so read the kernel's
/// `/scheme/sys/cpu` ("CPUs: N") as well.
fn host_cpu_count() -> u32 {
    let std = thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let sys = fs::read_to_string("/scheme/sys/cpu")
        .ok()
        .and_then(|s| s.lines().next().and_then(|l| l.strip_prefix("CPUs:")).and_then(|n| n.trim().parse().ok()))
        .unwrap_or(1);
    std.max(sys)
}

/// TSC rate of this CPU in kHz, measured against the wall clock over 50 ms.
fn measure_tsc_khz() -> u64 {
    let (t0, i0) = (unsafe { _rdtsc() }, Instant::now());
    sleep(Duration::from_millis(50));
    let (t1, i1) = (unsafe { _rdtsc() }, Instant::now());
    ((t1 - t0) as f64 / (i1 - i0).as_secs_f64() / 1000.0) as u64
}

/// XCR0 components the kernel lets a guest enable (x87, SSE, AVX): see the kernel's xstate.rs.
const GUEST_XCR0: u32 = 0b111;

/// CPUID as the guest sees it: the host's answers minus what this VMM cannot provide. `cr4` is
/// the guest's, for OSXSAVE; `id` the asking vCPU (its APIC ID), `ncpus` how many there are;
/// with `smp` the local APIC (x2APIC, TSC-deadline timer) and the topology are shown.
fn cpuid(leaf: u32, sub: u32, cr4: u64, id: u32, ncpus: u32, smp: bool) -> (u32, u32, u32, u32) {
    // Bits of an APIC ID that number the CPUs (leaf 0xB, AMD 0x8000_0008).
    let shift = 32 - (ncpus.max(1) - 1).leading_zeros();
    let host = |l: u32, s: u32| {
        let r = __cpuid_count(l, s);
        (r.eax, r.ebx, r.ecx, r.edx)
    };
    let max_basic = host(0, 0).0.min(0xD);
    let max_ext = host(0x8000_0000, 0).0;
    match leaf {
        0 => {
            let (_, b, c, d) = host(0, 0);
            (max_basic, b, c, d)
        }
        1 => {
            let (a, _, mut c, mut d) = host(1, 0);
            // ECX: drop MONITOR(3), VMX(5), x2APIC(21), TSC-deadline(24); keep XSAVE(26), AVX(28),
            // F16C(29), FMA(12) (the kernel switches XCR0 and the AVX state, xstate.rs); OSXSAVE(27)
            // mirrors the guest's CR4.OSXSAVE; set "running under a hypervisor" (31).
            c &= !((1 << 3) | (1 << 5) | (1 << 21) | (1 << 24) | (1 << 27));
            if cr4 & (1 << 18) != 0 && c & (1 << 26) != 0 {
                c |= 1 << 27;
            }
            c |= 1 << 31;
            let clflush = host(1, 0).1 & 0xFF00;
            if smp {
                // x2APIC (21) and the TSC-deadline timer (24) (apic.rs); EDX: APIC (9), HTT (28).
                c |= (1 << 21) | (1 << 24);
                d |= (1 << 9) | (1 << 28);
                (a, (id << 24) | (ncpus << 16) | clflush, c, d)
            } else {
                // EDX: no local APIC (9); one logical CPU, APIC ID 0.
                d &= !(1 << 9);
                (a, (1 << 16) | clflush, c, d)
            }
        }
        2..=0xD if leaf <= max_basic => match leaf {
            7 if sub == 0 => {
                // BMI1(3), AVX2(5), BMI2(8), ERMS(9), ADX(19): no VMM support needed. FSGSBASE,
                // SMEP/SMAP, AVX-512 stay off.
                let (_, b, _, _) = host(7, 0);
                (0, b & ((1 << 3) | (1 << 5) | (1 << 8) | (1 << 9) | (1 << 19)), 0, 0)
            }
            0xD => {
                // XSAVE layout for x87+SSE+AVX only; no XSAVEOPT/XSAVEC/XSAVES (sub-leaf 1).
                let (a0, _, _, _) = host(0xD, 0);
                let mask = a0 & GUEST_XCR0;
                let (avx_size, avx_off, _, _) = host(0xD, 2);
                let size = if mask & 4 != 0 { avx_off + avx_size } else { 576 };
                match sub {
                    0 => (mask, size, size, 0),
                    2 if mask & 4 != 0 => (avx_size, avx_off, 0, 0),
                    _ => (0, 0, 0, 0),
                }
            }
            0xB if smp => match sub {
                // x2APIC topology: one thread per core, `ncpus` cores in one package.
                0 => (0, 1, 1 << 8, id),
                1 => (shift, ncpus, (2 << 8) | 1, id),
                _ => (0, 0, sub, id),
            },
            4 | 0xB | 6 | 7 => (0, 0, 0, 0),
            _ => host(leaf, sub),
        },
        0x4000_0000 => {
            // Hypervisor signature: KVM's, with no KVM features (leaf 0x4000_0001 is all zero), so
            // Linux uses no paravirtual interfaces. Linux enables its VMware absolute mouse
            // (vmmouse, emulated here) only under a hypervisor it knows, VMware or KVM.
            let sig = b"KVMKVMKVM\0\0\0";
            let w = |i: usize| u32::from_le_bytes(sig[i..i + 4].try_into().unwrap());
            (0x4000_0001, w(0), w(4), w(8))
        }
        0x8000_0000 => (max_ext.min(0x8000_0008), 0, 0, 0),
        0x8000_0001 if max_ext >= 0x8000_0001 => {
            let (a, b, mut c, d) = host(0x8000_0001, 0);
            c &= !(1 << 2); // no nested SVM
            (a, b, c, d)
        }
        0x8000_0008 if max_ext >= 0x8000_0008 => {
            // AMD: core count (ECX 7:0, minus one) and APIC ID bits (15:12) of this VM.
            let (a, b, c, d) = host(leaf, 0);
            (a, b, (c & !0xF0FF) | (shift << 12) | (ncpus - 1), d)
        }
        0x8000_0002..=0x8000_0007 if leaf <= max_ext => host(leaf, sub),
        _ => (0, 0, 0, 0),
    }
}

#[derive(PartialEq)]
enum Icw {
    VectorBase,
    Cascade,
    Mode,
}

/// The emulated PC devices.
struct Machine {
    // 8250/16450 UART at 0x3F8, IRQ 4.
    ier: u8,
    lcr: u8,
    mcr: u8,
    scr: u8,
    rx: VecDeque<u8>,
    /// Terminal input not yet handed to the UART (held until Linux enables receive interrupts,
    /// since the 8250 driver flushes the receiver while it initializes).
    staged: VecDeque<u8>,
    /// Transmitter-empty interrupt pending (set after a write or when it gets enabled).
    thre_pending: bool,
    // 8259 PIC (master): vector base, mask, in-service bits.
    pic_base: u8,
    pic_mask: u8,
    pic_isr: u8,
    /// Initialization bytes still expected on port 0x21 after ICW1, in order; empty = normal mode.
    pic_icw: Vec<Icw>,
    // Slave 8259 PIC on the master's IRQ 2 (IRQs 8-15): vector base, mask, in-service bits.
    pic2_base: u8,
    pic2_mask: u8,
    pic2_isr: u8,
    pic2_icw: Vec<Icw>,
    /// i8042 PS/2 controller, keyboard, mouse (IRQ 1 and 12) and the VMware mouse backdoor.
    ps2: Ps2,
    // 8254 PIT channel 0.
    pit_reload: u16,
    pit_lsb: Option<u8>,
    pit_since: Instant,
    pit2: Pit2,
    port_61: u8,
    next_tick: Option<Instant>,
    timer_pending: bool,
    // CMOS index.
    cmos_index: u8,
    serial_line: Vec<u8>,
    /// The next byte starts a line; write the time before each line (stdout is a log).
    line_start: bool,
    log_times: bool,
    ticks: u64,
    absent_pages: u32,
    /// PCI config address latch (port 0xCF8).
    pci_addr: u32,
    device: Option<Passthrough>,
    /// Virtio functions, at PCI slots 2, 3, ...
    virtio: Vec<VirtioPci>,
    last_virtio_poll: Instant,
}

/// Guest IRQ line of the passed-through device (free on the master PIC).
const DEVICE_IRQ: u8 = 5;

/// A host PCI device given to the guest, shown to it as 00:01.0.
struct Passthrough {
    irq: File,
    /// Capability list as the guest sees it: (offset, next offset), MSI/MSI-X left out.
    caps: Vec<(u8, u8)>,
    /// Host interrupt count read but not yet acknowledged (the line stays masked until then).
    unacked: Option<usize>,
    pending: bool,
}

impl Passthrough {
    fn new(vm: &Vm, bdf: u16) -> io::Result<Self> {
        vm.assign(bdf)?;
        let mut i = 0u8;
        while i < 6 {
            let reg = 0x10 + 4 * i;
            let bar = vm.dev_cfg(reg)?;
            i += 1;
            if bar & 1 == 0 {
                // Memory BAR (64-bit ones take the next register too): size it, map it.
                let wide = bar & 0x6 == 0x4;
                let hi = if wide { vm.dev_cfg(reg + 4)? } else { 0 };
                vm.set_dev_cfg(reg, !0)?;
                let len = (!(vm.dev_cfg(reg)? & !0xF)).wrapping_add(1) as u64;
                vm.set_dev_cfg(reg, bar)?;
                if wide {
                    i += 1;
                }
                let base = (hi as u64) << 32 | (bar & !0xF) as u64;
                if base != 0 && len >= 4096 {
                    vm.map_mmio(base, len)?;
                    eprintln!("[iskra-vmm-linux] passthrough: MMIO {base:#x}+{len:#x} mapped into the guest");
                }
            } else {
                // I/O BAR: size it (write all ones, read back the mask, restore), then open it.
                vm.set_dev_cfg(reg, !0)?;
                let len = (!(vm.dev_cfg(reg)? & !3) as u64 + 1) & 0xFFFF;
                vm.set_dev_cfg(reg, bar)?;
                vm.allow_ports((bar & !3) as u64, len)?;
                eprintln!("[iskra-vmm-linux] passthrough: I/O ports {:#x}+{len:#x} open to the guest", bar & !3);
            }
        }
        // Walk the capability list and keep everything except MSI (0x05) and MSI-X (0x11).
        let mut kept = Vec::new();
        let mut ptr = if vm.dev_cfg(0x04)? & (1 << 20) != 0 { vm.dev_cfg(0x34)? as u8 & 0xFC } else { 0 };
        for _ in 0..48 {
            if ptr == 0 {
                break;
            }
            let head = vm.dev_cfg(ptr)?;
            if !matches!(head & 0xFF, 0x05 | 0x11) {
                kept.push(ptr);
            }
            ptr = (head >> 8) as u8 & 0xFC;
        }
        let caps = kept.iter().enumerate().map(|(i, &o)| (o, kept.get(i + 1).copied().unwrap_or(0))).collect();
        let line = vm.dev_cfg(0x3C)? & 0xFF;
        let irq = File::open(format!("/scheme/irq/{line}"))?;
        let id = vm.dev_cfg(0)?;
        eprintln!(
            "[iskra-vmm-linux] passthrough: {:02x}:{:02x}.{} ({:04x}:{:04x}) -> guest 00:01.0, host IRQ {line} -> guest IRQ {DEVICE_IRQ}, DMA via IOMMU",
            bdf >> 8,
            (bdf >> 3) & 0x1F,
            bdf & 7,
            id & 0xFFFF,
            id >> 16
        );
        Ok(Passthrough { irq, caps, unacked: None, pending: false })
    }

    /// Guest view of config dword `reg` of 00:01.0.
    fn config(&self, vm: &Vm, reg: u8) -> io::Result<u32> {
        let v = vm.dev_cfg(reg)?;
        let first = self.caps.first().map_or(0, |c| c.0);
        Ok(match reg {
            0x04 if first == 0 => v & !(1 << 20),            // status: no capability list
            0x34 => (v & !0xFF) | first as u32,              // capability pointer
            0x3C => (v & !0xFF) | DEVICE_IRQ as u32,         // interrupt line
            _ => match self.caps.iter().find(|c| c.0 == reg) {
                Some(&(_, next)) => (v & !0xFF00) | (next as u32) << 8, // relinked capability
                None => v,
            },
        })
    }
}

fn parse_bdf(s: &str) -> Option<u16> {
    let (bus, rest) = s.split_once(':')?;
    let (dev, func) = rest.split_once('.')?;
    let bus = u16::from_str_radix(bus, 16).ok()?;
    let dev = u16::from_str_radix(dev, 16).ok()?;
    let func = u16::from_str_radix(func, 16).ok()?;
    (bus < 256 && dev < 32 && func < 8).then_some(bus << 8 | dev << 3 | func)
}

impl Machine {
    fn new() -> Self {
        Machine {
            ier: 0,
            lcr: 0,
            mcr: 0,
            scr: 0,
            rx: VecDeque::new(),
            staged: VecDeque::new(),
            thre_pending: false,
            pic_base: 0x08,
            pic_mask: 0xFF,
            pic_isr: 0,
            pic_icw: Vec::new(),
            pic2_base: 0x70,
            pic2_mask: 0xFF,
            pic2_isr: 0,
            pic2_icw: Vec::new(),
            ps2: Ps2::new(),
            pit_reload: 0,
            pit_lsb: None,
            pit_since: Instant::now(),
            pit2: Pit2::default(),
            port_61: 0,
            next_tick: None,
            timer_pending: false,
            cmos_index: 0,
            serial_line: Vec::new(),
            line_start: true,
            log_times: !std::io::IsTerminal::is_terminal(&io::stdout()),
            ticks: 0,
            absent_pages: 0,
            pci_addr: 0,
            device: None,
            virtio: Vec::new(),
            last_virtio_poll: Instant::now(),
        }
    }

    fn tick_period(&self) -> Option<Duration> {
        let reload = if self.pit_reload == 0 { 65536.0 } else { self.pit_reload as f64 };
        (self.pit_reload != 0 || self.next_tick.is_some()).then(|| Duration::from_secs_f64(reload / PIT_HZ))
    }


    /// Mark IRQ 0 pending if the PIT has fired since the last tick.
    fn tick(&mut self) {
        let (Some(due), Some(period)) = (self.next_tick, self.tick_period()) else { return };
        let now = Instant::now();
        if now < due {
            return;
        }
        // Missed ticks collapse into one, like a real interrupt line.
        let mut next = due + period;
        while next <= now {
            next += period;
        }
        self.next_tick = Some(next);
        self.timer_pending = true;
    }

    /// Move terminal input into the UART once Linux listens for it.
    fn take_input(&mut self, input: &Receiver<u8>) {
        while let Ok(byte) = input.try_recv() {
            self.staged.push_back(byte);
        }
        // Receive interrupts on and OUT2 (the PC's IRQ gate) set outside loopback: the driver is
        // past its probe and FIFO flushes, so nothing typed is thrown away.
        if self.ier & 0x01 != 0 && self.mcr & 0x18 == 0x08 {
            self.rx.extend(self.staged.drain(..));
        }
    }

    /// Serial interrupt identification: receive data first, then transmitter empty.
    fn uart_irq(&self) -> Option<u8> {
        if self.ier & 0x01 != 0 && !self.rx.is_empty() {
            Some(0x04)
        } else if self.ier & 0x02 != 0 && self.thre_pending {
            Some(0x02)
        } else {
            None
        }
    }

    /// The IRQ to inject next, if any: one at a time (the PIC has nothing in service, which also
    /// matches the kernel's single pending-interrupt slot), in PC priority order (0, 1, 2 = the
    /// slave's 8-15, then 3-7), masks respected.
    fn next_irq(&self) -> Option<u8> {
        if self.pic_isr != 0 || self.pic2_isr != 0 {
            None
        } else if self.timer_pending && self.pic_mask & 0x01 == 0 {
            Some(0)
        } else if self.ps2.irq1 && self.pic_mask & 0x02 == 0 {
            Some(1)
        } else if self.ps2.irq12 && self.pic_mask & 0x04 == 0 && self.pic2_mask & 0x10 == 0 {
            Some(12)
        } else if self.uart_irq().is_some() && self.pic_mask & 0x10 == 0 {
            Some(4)
        } else if self.device.as_ref().is_some_and(|d| d.pending) && self.pic_mask & (1 << DEVICE_IRQ) == 0 {
            Some(DEVICE_IRQ)
        } else {
            self.virtio.iter().find(|v| v.pending && self.irq_unmasked(v.irq)).map(|v| v.irq)
        }
    }

    /// Is `irq` (0-15) open on the PIC pair (the slave's lines also need the cascade, IRQ 2)?
    fn irq_unmasked(&self, irq: u8) -> bool {
        if irq < 8 {
            self.pic_mask & (1 << irq) == 0
        } else {
            self.pic_mask & 0x04 == 0 && self.pic2_mask & (1 << (irq - 8)) == 0
        }
    }

    /// Received packets and other device work, at most every millisecond.
    fn poll_virtio(&mut self, vm: &Vm) {
        if self.virtio.is_empty() || self.last_virtio_poll.elapsed() < Duration::from_millis(1) {
            return;
        }
        self.last_virtio_poll = Instant::now();
        for v in &mut self.virtio {
            v.poll(vm);
        }
    }

    /// Pick up a new host interrupt of the passed-through device.
    fn poll_device(&mut self) -> io::Result<()> {
        let Some(d) = self.device.as_mut() else { return Ok(()) };
        if d.unacked.is_none() {
            let mut b = [0u8; 8];
            if (&d.irq).read(&mut b)? == 8 {
                d.unacked = Some(usize::from_ne_bytes(b));
                d.pending = true;
            }
        }
        Ok(())
    }

    /// The guest finished its handler for the device IRQ: unmask the host line again. If the
    /// device still asserts it (level-triggered), the host sees a new interrupt.
    fn device_eoi(&mut self) -> io::Result<()> {
        if let Some(d) = self.device.as_mut() {
            d.pending = false;
            if let Some(count) = d.unacked.take() {
                (&d.irq).write(&count.to_ne_bytes())?;
            }
        }
        Ok(())
    }

    /// PCI config mechanism #1: 0xCF8 address, 0xCFC-0xCFF data. Bus 0 holds a host bridge at
    /// 00:00.0 (Linux's sanity check wants one) and the passed-through device at 00:01.0.
    fn pci_config(&mut self, vm: &Vm, port: u16, size: u32, write: Option<u32>) -> io::Result<u32> {
        if port == 0xCF8 {
            if size == 4 {
                match write {
                    Some(v) => self.pci_addr = v,
                    None => return Ok(self.pci_addr),
                }
            }
            return Ok(!0);
        }
        let a = self.pci_addr;
        let (enabled, bus, devfn, reg) = (a >> 31 == 1, (a >> 16) & 0xFF, (a >> 8) & 0xFF, (a & 0xFC) as u8);
        let shift = 8 * (port as u32 - 0xCFC);
        let mask = if size == 4 { !0u32 } else { ((1u32 << (8 * size)) - 1) << shift };
        let passed = enabled && bus == 0 && devfn == 0x08 && self.device.is_some();
        let current = if !enabled || bus != 0 {
            !0
        } else if devfn == 0 {
            match reg {
                0x00 => 0x29C0_8086, // Intel Q35 host bridge IDs
                0x08 => 0x0600_0000, // class: host bridge
                _ => 0,
            }
        } else if passed {
            self.device.as_ref().unwrap().config(vm, reg)?
        } else if let Some(v) = self.virtio_at(enabled, bus, devfn) {
            self.virtio[v].config_read(reg)
        } else {
            !0
        };
        match write {
            None => Ok((current & mask) >> shift),
            Some(v) => {
                if passed && reg != 0x3C {
                    let raw = vm.dev_cfg(reg)?;
                    vm.set_dev_cfg(reg, (raw & !mask) | ((v << shift) & mask))?;
                } else if let Some(i) = self.virtio_at(enabled, bus, devfn) {
                    let merged = (current & !mask) | ((v << shift) & mask);
                    self.virtio[i].config_write(reg, merged);
                }
                Ok(0)
            }
        }
    }

    /// Index of the virtio function at bus 0, `devfn` (function 0 of slots 2, 3, ...).
    fn virtio_at(&self, enabled: bool, bus: u32, devfn: u32) -> Option<usize> {
        let slot = (devfn >> 3) as usize;
        (enabled && bus == 0 && devfn & 7 == 0 && slot >= 2 && slot - 2 < self.virtio.len()).then(|| slot - 2)
    }

    fn deliver(&mut self, vm: &Vm) -> io::Result<()> {
        let Some(irq) = self.next_irq() else { return Ok(()) };
        match irq {
            0 => {
                self.timer_pending = false;
                self.ticks += 1;
            }
            1 => self.ps2.irq1 = false,
            12 => self.ps2.irq12 = false,
            n => {
                if let Some(v) = self.virtio.iter_mut().find(|v| v.irq == n && v.pending) {
                    v.pending = false;
                }
            }
        }
        if irq >= 8 {
            self.pic_isr |= 1 << 2; // the cascade line
            self.pic2_isr |= 1 << (irq - 8);
            return vm.inject(self.pic2_base + (irq - 8));
        }
        self.pic_isr |= 1 << irq;
        vm.inject(self.pic_base + irq)
    }

    fn io(&mut self, vm: &Vm, exit: &iskra_vmm::Exit) -> io::Result<()> {
        let mut r = vm.regs()?;
        let is_in = exit.info1 & 1 != 0;
        let port = (exit.info1 >> 16) as u16;
        let size = ((exit.info1 >> 4) & 0x7) as u32; // 1, 2 or 4 bytes
        if exit.info1 & (1 << 2) != 0 {
            eprintln!("\n[iskra-vmm-linux] string I/O on port {port:#x} is not supported (rip {:#x})", r.rip);
            std::process::exit(1);
        }
        if let Some(d) = self.virtio.iter_mut().find(|d| d.owns_port(port)) {
            let mask: u64 = match size {
                1 => 0xFF,
                2 => 0xFFFF,
                _ => 0xFFFF_FFFF,
            };
            if is_in {
                let v = d.io_read(port, size) as u64;
                r.gpr[0] = (r.gpr[0] & !mask) | (v & mask);
                r.rip = exit.info2;
                return vm.set_regs(&r);
            }
            d.io_write(vm, port, (r.gpr[0] & mask) as u32);
            return vm.set_rip(exit.info2);
        }
        if port == VMWARE_PORT && is_in && size == 4 {
            self.ps2.backdoor(&mut r);
            r.rip = exit.info2;
            return vm.set_regs(&r);
        }
        if (0xCF8..=0xCFF).contains(&port) {
            let mask: u64 = match size {
                1 => 0xFF,
                2 => 0xFFFF,
                _ => 0xFFFF_FFFF,
            };
            if is_in {
                let v = self.pci_config(vm, port, size, None)?;
                r.gpr[0] = (r.gpr[0] & !mask) | (v as u64 & mask);
                r.rip = exit.info2;
                return vm.set_regs(&r);
            }
            self.pci_config(vm, port, size, Some((r.gpr[0] & mask) as u32))?;
            return vm.set_rip(exit.info2);
        }
        let value = r.gpr[0] as u8;
        if is_in {
            let v: u32 = self.read(port).into();
            let v = if size == 1 { v } else { v | 0xFFFF_FF00 };
            let mask: u64 = match size {
                1 => 0xFF,
                2 => 0xFFFF,
                _ => 0xFFFF_FFFF,
            };
            r.gpr[0] = (r.gpr[0] & !mask) | (v as u64 & mask);
            r.rip = exit.info2;
            return vm.set_regs(&r);
        }
        self.write(port, value)?;
        vm.set_rip(exit.info2)
    }

    fn read(&mut self, port: u16) -> u8 {
        match port {
            0x3F8 if self.lcr & 0x80 == 0 => self.rx.pop_front().unwrap_or(0), // RBR
            0x3F9 if self.lcr & 0x80 == 0 => self.ier,
            0x3FA => match self.uart_irq() {
                Some(0x02) => {
                    self.thre_pending = false; // reading IIR clears the THRE interrupt
                    0x02
                }
                Some(id) => id,
                None => 0x01,
            },
            0x3FB => self.lcr,
            0x3FC => self.mcr,
            0x3FD => 0x60 | !self.rx.is_empty() as u8,   // LSR: THRE | TEMT, DR if data waits
            0x3FE if self.mcr & 0x10 != 0 => {
                // Loopback: modem status mirrors the modem control lines (8250 autodetection).
                let m = self.mcr;
                ((m & 0x01) << 5) | ((m & 0x02) << 3) | ((m & 0x04) << 4) | ((m & 0x08) << 4)
            }
            0x3FE => 0xB0,                               // MSR: DCD, DSR, CTS
            0x3FF => self.scr,
            0x20 => self.pic_isr,                        // PIC ISR (OCW3 read-select ignored)
            0x21 => self.pic_mask,
            0xA0 => self.pic2_isr,
            0xA1 => self.pic2_mask,
            0x60 => self.ps2.read_data(),
            0x64 => self.ps2.status(),
            0x40 => {
                // PIT channel 0 counter, counting down from the reload value.
                let reload = if self.pit_reload == 0 { 65536.0 } else { self.pit_reload as f64 };
                let ticks = self.pit_since.elapsed().as_secs_f64() * PIT_HZ;
                (reload - ticks % reload) as u32 as u8
            }
            0x42 => self.pit2.read(),
            // Speaker/gate port: the bits written, and OUT2 (bit 5) once channel 2 has counted down.
            0x61 => self.port_61 | (self.pit2.done() as u8) << 5,
            0x71 => match self.cmos_index & 0x7F {
                0x0A => 0x26,                            // UIP clear
                0x0B => 0x02,                            // 24-hour, BCD
                0x0D => 0x80,                            // valid RAM/time
                i @ (0x00 | 0x02 | 0x04 | 0x06 | 0x07 | 0x08 | 0x09 | 0x32) => rtc(i),
                _ => 0,
            },
            _ => 0xFF,                                   // nothing here
        }
    }

    fn write(&mut self, port: u16, v: u8) -> io::Result<()> {
        match port {
            0x3F8 if self.lcr & 0x80 == 0 => {
                // Console output, flushed per line so it interleaves well with the host terminal.
                self.serial_line.push(v);
                // Line-buffered while the kernel prints logs; once userspace drives the port with
                // interrupts (a shell prompt has no newline), flush every byte.
                if v == b'\n' || self.serial_line.len() > 512 || self.ier & 0x02 != 0 {
                    let mut out = io::stdout().lock();
                    // In a log file, each line starts with the host's time (the guest's clocks
                    // disagree with each other while it boots).
                    if self.line_start && self.log_times {
                        write!(out, "[{:.1} s] ", since_start())?;
                    }
                    self.line_start = self.serial_line.ends_with(b"\n");
                    out.write_all(&self.serial_line)?;
                    out.flush()?;
                    self.serial_line.clear();
                }
                self.thre_pending = true; // transmitted at once: the holding register is empty again
            }
            0x3F9 if self.lcr & 0x80 == 0 => {
                if v & 0x02 != 0 && self.ier & 0x02 == 0 {
                    self.thre_pending = true; // enabling THRE with an empty transmitter interrupts
                }
                self.ier = v & 0x0F;
            }
            0x3FB => self.lcr = v,
            0x3FC => self.mcr = v,
            0x3FF => self.scr = v,
            0x20 if v & 0x10 != 0 => {
                // ICW1: ICW2 (vector base) follows on 0x21, then ICW3 unless single mode (bit 1),
                // then ICW4 if requested (bit 0). Kept in order of arrival.
                self.pic_icw = vec![Icw::VectorBase];
                if v & 0x02 == 0 {
                    self.pic_icw.push(Icw::Cascade);
                }
                if v & 0x01 != 0 {
                    self.pic_icw.push(Icw::Mode);
                }
            }
            0x20 if v & 0x18 == 0 && v & 0x20 != 0 => {
                // OCW2 end of interrupt: specific (bit 6, IRQ in bits 0-2) or the highest in service.
                let before = self.pic_isr;
                if v & 0x40 != 0 {
                    self.pic_isr &= !(1 << (v & 7));
                } else {
                    self.pic_isr &= self.pic_isr.wrapping_sub(1);
                }
                if before & !self.pic_isr & (1 << DEVICE_IRQ) != 0 {
                    self.device_eoi()?;
                }
            }
            0x20 => {} // other OCW2/OCW3 commands need no state here
            0x21 if self.pic_icw.is_empty() => self.pic_mask = v,
            0x21 => {
                if self.pic_icw.remove(0) == Icw::VectorBase {
                    self.pic_base = v & 0xF8;
                }
            }
            0xA0 if v & 0x10 != 0 => {
                self.pic2_icw = vec![Icw::VectorBase];
                if v & 0x02 == 0 {
                    self.pic2_icw.push(Icw::Cascade);
                }
                if v & 0x01 != 0 {
                    self.pic2_icw.push(Icw::Mode);
                }
            }
            0xA0 if v & 0x18 == 0 && v & 0x20 != 0 => {
                if v & 0x40 != 0 {
                    self.pic2_isr &= !(1 << (v & 7));
                } else {
                    self.pic2_isr &= self.pic2_isr.wrapping_sub(1);
                }
            }
            0xA0 => {}
            0xA1 if self.pic2_icw.is_empty() => self.pic2_mask = v,
            0xA1 => {
                if self.pic2_icw.remove(0) == Icw::VectorBase {
                    self.pic2_base = v & 0xF8;
                }
            }
            0x60 => self.ps2.write_data(v),
            0x64 => self.ps2.command(v),
            0x42 => self.pit2.write(v),
            0x61 => self.port_61 = v & 0x03,
            0x43 if v >> 6 == 2 => self.pit2.command(v),
            0x43 => {
                // Mode/command: channel 0, lobyte/hibyte access starts a new reload value.
                if v >> 6 == 0 && (v >> 4) & 3 == 3 {
                    self.pit_lsb = None;
                }
            }
            0x40 => match self.pit_lsb.take() {
                None => self.pit_lsb = Some(v),
                Some(lsb) => {
                    self.pit_reload = u16::from_le_bytes([lsb, v]);
                    self.pit_since = Instant::now();
                    self.next_tick = Some(Instant::now() + self.tick_period().unwrap());
                }
            },
            0x70 => self.cmos_index = v,
            _ => {}                                      // ignored (0x80 delays, unknown devices)
        }
        Ok(())
    }
}

/// PIT channel 2, which Linux measures the CPU's speed with, before its console works. It must
/// count: Linux reads it until it changes, or 100,000 times, which took 12 s on Proxmox (each read
/// leaves the guest). Counts down once (mode 0), low byte first; the gate is always open.
#[derive(Default)]
struct Pit2 {
    lsb: Option<u8>,
    /// What was loaded, and when.
    load: Option<(u32, Instant)>,
    /// A latched value, and whether the next read is of the high byte.
    latch: Option<u16>,
    high: bool,
}

impl Pit2 {
    fn ticks(since: &Instant) -> u64 {
        (since.elapsed().as_secs_f64() * PIT_HZ) as u64
    }

    fn count(&self) -> u16 {
        // Past zero it goes on from 0xFFFF, as the real one does.
        self.load.as_ref().map_or(0, |(n, since)| (*n as u64).wrapping_sub(Self::ticks(since)) as u16)
    }

    fn done(&self) -> bool {
        self.load.as_ref().is_some_and(|(n, since)| Self::ticks(since) >= *n as u64)
    }

    fn command(&mut self, v: u8) {
        if (v >> 4) & 3 == 0 {
            self.latch.get_or_insert(self.count());
        } else {
            *self = Pit2::default();
        }
    }

    fn write(&mut self, v: u8) {
        match self.lsb.take() {
            None => self.lsb = Some(v),
            Some(lsb) => {
                let n = u16::from_le_bytes([lsb, v]);
                self.load = Some((if n == 0 { 0x1_0000 } else { n as u32 }, Instant::now()));
                self.high = false;
            }
        }
    }

    fn read(&mut self) -> u8 {
        let [low, high] = self.latch.unwrap_or_else(|| self.count()).to_le_bytes();
        self.high = !self.high;
        if self.high {
            return low;
        }
        self.latch = None;
        high
    }
}

/// Input from the VM's window, for the PS/2 devices.
enum Ui {
    /// Orbital scancode (PS/2 set 1, extended keys without their 0xE0), pressed.
    Key(u8, bool),
    /// Pointer position in framebuffer pixels.
    Pointer(i32, i32),
    /// Left, middle, right.
    Buttons(bool, bool, bool),
    /// Wheel steps, up positive.
    Wheel(i32),
}

/// VMware's I/O backdoor port, as used by Linux's vmmouse driver.
const VMWARE_PORT: u16 = 0x5658;
const VMWARE_MAGIC: u32 = 0x564D_5868;

/// i8042 PS/2 controller with a keyboard (IRQ 1) and a mouse (IRQ 12), and the VMware absolute
/// pointer behind the backdoor port. The controller translates to scancode set 1 (Linux's
/// default), which is what Orbital's scancodes already are, so keys pass straight through.
/// The VMware pointer is the PS/2 mouse plus a queue of absolute positions read through the
/// backdoor; a 3-byte PS/2 packet tells Linux to read the queue. Without it (Linux decided
/// against vmmouse), the mouse sends ordinary relative packets.
struct Ps2 {
    /// Controller configuration byte: 0x01 keyboard IRQ, 0x02 mouse IRQ, 0x10/0x20 port disabled,
    /// 0x40 translation.
    ctr: u8,
    /// The output buffer: (byte, came from the mouse).
    out: Option<(u8, bool)>,
    /// Controller command answers, then keyboard bytes, then mouse bytes, in that priority.
    ctl: VecDeque<u8>,
    kbd: VecDeque<u8>,
    aux: VecDeque<u8>,
    /// Controller command waiting for its data byte on port 0x60.
    pending: Option<u8>,
    kbd_param: Option<u8>,
    aux_param: Option<u8>,
    /// The mouse reports movement (enabled with 0xF4).
    streaming: bool,
    irq1: bool,
    irq12: bool,
    /// VMware absolute pointer: on, and its queue of 4-word reports.
    vmmouse: bool,
    vm_queue: VecDeque<u32>,
    pos: (i32, i32),
    buttons: (bool, bool, bool),
}

impl Ps2 {
    fn new() -> Self {
        Ps2 {
            ctr: 0x65,
            out: None,
            ctl: VecDeque::new(),
            kbd: VecDeque::new(),
            aux: VecDeque::new(),
            pending: None,
            kbd_param: None,
            aux_param: None,
            streaming: false,
            irq1: false,
            irq12: false,
            vmmouse: false,
            vm_queue: VecDeque::new(),
            pos: (0, 0),
            buttons: (false, false, false),
        }
    }

    /// Load the next byte into the empty output buffer and raise its interrupt.
    fn refill(&mut self) {
        if self.out.is_some() {
            return;
        }
        if let Some(b) = self.ctl.pop_front() {
            self.out = Some((b, false));
        } else if let Some(b) = self.kbd.pop_front() {
            self.out = Some((b, false));
            self.irq1 = self.ctr & 0x01 != 0;
        } else if let Some(b) = self.aux.pop_front() {
            self.out = Some((b, true));
            self.irq12 = self.ctr & 0x02 != 0;
        }
    }

    fn status(&mut self) -> u8 {
        self.refill();
        // SYS flag, keyboard unlocked, output full, mouse data.
        0x14 | match self.out {
            Some((_, aux)) => 0x01 | (aux as u8) << 5,
            None => 0,
        }
    }

    fn read_data(&mut self) -> u8 {
        self.refill();
        let b = self.out.take().map_or(0, |(b, _)| b);
        self.refill();
        b
    }

    fn command(&mut self, c: u8) {
        match c {
            0x20 => self.ctl.push_back(self.ctr),
            0x21..=0x3F => self.ctl.push_back(0),
            0x60 | 0xD1..=0xD4 => self.pending = Some(c),
            0xA7 => self.ctr |= 0x20,
            0xA8 => self.ctr &= !0x20,
            0xA9 | 0xAB => self.ctl.push_back(0x00), // port tests: no error
            0xAA => self.ctl.push_back(0x55),        // self-test passed
            0xAD => self.ctr |= 0x10,
            0xAE => self.ctr &= !0x10,
            0xC0 => self.ctl.push_back(0x00),
            0xD0 => self.ctl.push_back(0x01),
            _ => {} // output port pulses, reset: ignored
        }
        self.refill();
    }

    fn write_data(&mut self, v: u8) {
        match self.pending.take() {
            Some(0x60) => self.ctr = v,
            Some(0xD1) => {}
            Some(0xD2) => self.kbd.push_back(v), // loopback as if from the keyboard
            Some(0xD3) => self.aux.push_back(v), // ... or from the mouse
            Some(0xD4) => self.mouse_command(v),
            _ => self.keyboard_command(v),
        }
        self.refill();
    }

    fn keyboard_command(&mut self, v: u8) {
        if self.kbd_param.take().is_some() {
            self.kbd.push_back(0xFA); // LEDs, typematic rate, scancode set: acknowledged
            return;
        }
        match v {
            0xFF => self.kbd.extend([0xFA, 0xAA]),       // reset, self-test passed
            0xF2 => self.kbd.extend([0xFA, 0xAB, 0x41]), // MF2 keyboard (translated ID)
            0xEE => self.kbd.push_back(0xEE),            // echo
            0xED | 0xF0 | 0xF3 => {
                self.kbd_param = Some(v);
                self.kbd.push_back(0xFA);
            }
            _ => self.kbd.push_back(0xFA),
        }
    }

    fn mouse_command(&mut self, v: u8) {
        if self.aux_param.take().is_some() {
            self.aux.push_back(0xFA); // sample rate, resolution: acknowledged
            return;
        }
        match v {
            0xFF => {
                self.streaming = false;
                self.aux.extend([0xFA, 0xAA, 0x00]); // reset: self-test passed, ID 0
            }
            0xF2 => self.aux.extend([0xFA, 0x00]),             // ID: standard mouse
            0xE9 => self.aux.extend([0xFA, 0x00, 0x02, 0x64]), // status: 4 counts/mm, 100/s
            0xEB => self.aux.extend([0xFA, 0x08, 0x00, 0x00]), // read data: no motion
            0xE8 | 0xF3 => {
                self.aux_param = Some(v);
                self.aux.push_back(0xFA);
            }
            0xF4 => {
                self.streaming = true;
                self.aux.push_back(0xFA);
            }
            0xF5 | 0xF6 => {
                self.streaming = false;
                self.aux.push_back(0xFA);
            }
            _ => self.aux.push_back(0xFA),
        }
    }

    /// The VMware backdoor (`in eax, dx` with eax = magic, ecx = command, ebx = argument).
    fn backdoor(&mut self, r: &mut Regs) {
        let (eax, ebx, cmd) = (r.gpr[0] as u32, r.gpr[3] as u32, r.gpr[1] as u16);
        let set = |r: &mut Regs, i: usize, v: u32| r.gpr[i] = (r.gpr[i] & !0xFFFF_FFFF) | v as u64;
        if eax != VMWARE_MAGIC {
            return;
        }
        match cmd {
            10 => {
                // GETVERSION: version in eax, magic in ebx says "VMware here".
                set(r, 0, 6);
                set(r, 3, VMWARE_MAGIC);
            }
            39 => {
                // ABSPOINTER_DATA: ebx words from the queue into eax, ebx, ecx, edx.
                for reg in [0, 3, 1, 2].into_iter().take(ebx.min(4) as usize) {
                    let w = self.vm_queue.pop_front().unwrap_or(0);
                    set(r, reg, w);
                }
            }
            40 => set(r, 0, self.vm_queue.len() as u32), // ABSPOINTER_STATUS: queued words
            41 => match ebx {
                // ABSPOINTER_COMMAND
                0x4541_4552 => {
                    // enable: the queue starts with the version ID
                    self.vm_queue.clear();
                    self.vm_queue.push_back(0x3442_554A);
                }
                0x0000_00F5 => {
                    self.vmmouse = false;
                    self.vm_queue.clear();
                }
                0x5342_4152 => self.vmmouse = true, // request absolute
                0x4C45_5252 => self.vmmouse = false, // request relative
                _ => {}
            },
            _ => set(r, 0, !0),
        }
    }

    fn ui(&mut self, event: Ui) {
        match event {
            Ui::Key(code, pressed) => self.key(code, pressed),
            Ui::Pointer(x, y) => self.pointer(x, y, 0),
            Ui::Buttons(l, m, r) => {
                self.buttons = (l, m, r);
                self.pointer(self.pos.0, self.pos.1, 0);
            }
            Ui::Wheel(z) => self.pointer(self.pos.0, self.pos.1, z),
        }
        self.refill();
    }

    fn key(&mut self, code: u8, pressed: bool) {
        // Orbital codes for the numeric keypad and right Alt, as set 1 (0xE0 = extended key).
        let (ext, sc) = match code {
            0 => return,
            0x70..=0x79 => (false, [0x52, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49][(code - 0x70) as usize]),
            0x7A => (false, 0x53),
            0x7B => (false, 0x4A),
            0x7C => (false, 0x4E),
            0x7D => (false, 0x37),
            0x7E => (true, 0x35),
            0x7F => (true, 0x1C),
            0x64 => (true, 0x38),
            0x47..=0x49 | 0x4B | 0x4D | 0x4F..=0x53 | 0x5B..=0x5D => (true, code),
            c if c < 0x60 => (false, c),
            _ => return,
        };
        if self.kbd.len() > 1024 {
            return; // nobody is reading
        }
        if ext {
            self.kbd.push_back(0xE0);
        }
        self.kbd.push_back(if pressed { sc } else { sc | 0x80 });
    }

    fn pointer(&mut self, x: i32, y: i32, wheel: i32) {
        let x = x.clamp(0, fb_w() as i32 - 1);
        let y = y.clamp(0, fb_h() as i32 - 1);
        let (dx, dy) = (x - self.pos.0, y - self.pos.1);
        self.pos = (x, y);
        if !self.streaming || self.aux.len() > 96 {
            return;
        }
        let (l, m, r) = self.buttons;
        if self.vmmouse {
            if self.vm_queue.len() < 4 * 64 {
                let status = (l as u32) << 5 | (r as u32) << 4 | (m as u32) << 3;
                let ax = (x as u32 * 0xFFFF) / (fb_w() as u32 - 1);
                let ay = (y as u32 * 0xFFFF) / (fb_h() as u32 - 1);
                self.vm_queue.extend([status, ax, ay, (-wheel) as u32]);
            }
            self.aux.extend([0x08, 0, 0]); // "read the queue"
            return;
        }
        // Relative PS/2 packet: buttons and signs, then X and Y (Y grows upwards).
        let (dx, dy) = (dx.clamp(-255, 255), (-dy).clamp(-255, 255));
        let b0 = 0x08 | l as u8 | (r as u8) << 1 | (m as u8) << 2 | ((dx < 0) as u8) << 4 | ((dy < 0) as u8) << 5;
        self.aux.extend([b0, dx as u8, dy as u8]);
    }
}

/// Exit codes of --watch-blank: no page painted in time, with the window hidden or shown.
const EXIT_BLANK_HIDDEN: i32 = 75;
const EXIT_BLANK_SHOWN: i32 = 76;
/// How long the guest may take to paint its page (a normal start takes about 25 s).
const PAINT_LIMIT: Duration = Duration::from_secs(90);

/// Listens on `path` (root only); every connection is a request to show the window.
fn show_requests(path: &str) -> io::Result<Receiver<()>> {
    use std::os::unix::{fs::PermissionsExt, net::UnixListener};
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for conn in listener.incoming() {
            if conn.is_ok() && tx.send(()).is_err() {
                return;
            }
        }
    });
    Ok(rx)
}

/// Whether the lower three quarters of the screen (below Chromium's toolbar) show a page: a blank
/// page is one colour and the boot console a few, the start page's gradient has many.
fn painted(frame: &[u8]) -> bool {
    let (w, h) = (fb_w(), fb_h());
    let mut colours = std::collections::HashSet::new();
    for y in (h / 4..h).step_by((h / 48).max(1)) {
        for x in (0..w).step_by((w / 48).max(1)) {
            let i = (y * w + x) * 4;
            colours.insert([frame[i], frame[i + 1], frame[i + 2]]);
        }
    }
    colours.len() > 16
}

/// Show guest frames in an Iskra window, and send the window's input back. With `show`, there is
/// no window until a request arrives, and closing the window goes back to waiting (the guest keeps
/// running); without it, the window opens at once and closing it ends the VM.
/// Returns without a desktop (no Orbital), so the serial console keeps working on its own.
// ponytail: reads the whole frame, 60 times a second while something happens and 10 times when
// idle, and only shows it if it changed; virtio-gpu (the guest says what changed) is the real fix.
fn display(mem: Arc<Vm>, ui: mpsc::Sender<Ui>, title: &str, show: Option<Receiver<()>>, watch_blank: bool) {
    use mpsc::RecvTimeoutError::{Disconnected, Timeout};
    use orbclient::{Color, EventOption, Renderer, Window, WindowFlag};
    let mut frame = vec![0u8; fb_w() * fb_h() * 4];
    let started = Instant::now();
    let mut waiting_for_page = watch_blank;
    // Call with a fresh frame; ends the VM if the page is overdue.
    let mut check = |frame: &[u8], code: i32| {
        if waiting_for_page && painted(frame) {
            waiting_for_page = false;
            eprintln!("[{:.1} s] page painted", since_start());
        } else if waiting_for_page && started.elapsed() > PAINT_LIMIT {
            eprintln!("[iskra-vmm-linux] no page after {} s; giving up", PAINT_LIMIT.as_secs());
            std::process::exit(code);
        }
    };
    loop {
        if let Some(show) = &show {
            loop {
                match show.recv_timeout(Duration::from_secs(2)) {
                    Ok(()) => break,
                    Err(Disconnected) => return,
                    Err(Timeout) => {
                        // The frame is only needed until the page has been seen.
                        if watch_blank && mem.read_mem(FB_AT, &mut frame).is_ok() {
                            check(&frame, EXIT_BLANK_HIDDEN);
                        }
                    }
                }
            }
        }
        // Started early (e.g. by a boot script) the desktop may not be up yet: wait up to a minute.
        let mut tries = 0;
        let mut win = loop {
            // Centred, below the top edge (the header is drawn above the window).
            let x = orbclient::get_display_size().map_or(80, |(w, _)| (w as i32 - fb_w() as i32) / 2).max(0);
            match Window::new_flags(x, 44, fb_w() as u32, fb_h() as u32, title, &[WindowFlag::Async]) {
                Some(w) => break w,
                None if tries < 120 && std::path::Path::new("/scheme/orbital").exists() || tries < 20 => {
                    tries += 1;
                    sleep(Duration::from_millis(500));
                }
                None => {
                    eprintln!("[iskra-vmm-linux] no desktop window (Orbital unavailable); display not shown");
                    return;
                }
            }
        };
        eprintln!("[iskra-vmm-linux] display: window \"{title}\" {}x{}", fb_w(), fb_h());
        // The guest's framebuffer, read through a handle that never runs (so vCPUs may be in the
        // guest meanwhile).
        let mut next = Instant::now();
        let mut shown: Vec<u8> = Vec::new();
        let mut busy_until = Instant::now();
        'shown: loop {
            if Instant::now() >= next {
                let read = mem.read_mem(FB_AT, &mut frame).is_ok();
                let changed = read && shown != frame;
                if changed {
                    busy_until = Instant::now() + Duration::from_secs(1);
                }
                let busy = Instant::now() < busy_until;
                next = Instant::now() + Duration::from_millis(if busy { 16 } else { 100 });
                if read {
                    check(&frame, EXIT_BLANK_SHOWN);
                }
                if changed {
                    shown.clone_from(&frame);
                    for (px, c) in win.data_mut().iter_mut().zip(frame.chunks_exact(4)) {
                        *px = Color { data: u32::from_le_bytes([c[0], c[1], c[2], 0xFF]) };
                    }
                    win.sync();
                }
            }
            sleep(Duration::from_millis(2));
            for event in win.events() {
                // The answer to this input should be seen at once.
                busy_until = Instant::now() + Duration::from_secs(1);
                next = next.min(Instant::now() + Duration::from_millis(16));
                let sent = match event.to_option() {
                    EventOption::Quit(_) if show.is_none() => std::process::exit(0),
                    EventOption::Quit(_) => break 'shown,
                    EventOption::Key(k) => ui.send(Ui::Key(k.scancode, k.pressed)),
                    EventOption::Mouse(m) => ui.send(Ui::Pointer(m.x, m.y)),
                    EventOption::Button(b) => ui.send(Ui::Buttons(b.left, b.middle, b.right)),
                    EventOption::Scroll(s) => ui.send(Ui::Wheel(s.y)),
                    _ => Ok(()),
                };
                if sent.is_err() {
                    return;
                }
            }
        }
        // Hidden: nothing stays pressed, and requests made while it was open are done.
        drop(win);
        let _ = ui.send(Ui::Buttons(false, false, false));
        if let Some(show) = &show {
            while show.try_recv().is_ok() {}
        }
    }
}
