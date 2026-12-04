//! Virtio devices for Iskra's VMMs: the legacy (0.9.5) PCI transport, split virtqueues, and the
//! device back ends (net in net.rs, block and entropy here).
//!
//! Legacy virtio needs only an I/O BAR and INTx, which Linux drives on a PC without ACPI, MSI or
//! an IOAPIC, so it fits iskra-vmm-linux's machine as it is. Each device is a PCI function with
//! a pre-assigned I/O BAR and a fixed IRQ line on the 8259 pair.
//!
//! Guest memory is reached through the VM handle (`Vm::read_mem` / `write_mem`), so a queue
//! operation is a few system calls; fine for a NIC and a disk, revisit for 10 GbE.
//!
//! References: the virtio 1.x spec, sections 2.7 (split virtqueues) and 4.1.4.8 (legacy PCI
//! interface); FreeBSD bhyve's pci_virtio_*.c and virtio.c for the device model's shape.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
};

use crate::Vm;

pub const VENDOR: u16 = 0x1AF4;

/// Legacy virtio PCI register offsets in the I/O BAR.
const REG_DEVICE_FEATURES: u16 = 0x00;
const REG_GUEST_FEATURES: u16 = 0x04;
const REG_QUEUE_PFN: u16 = 0x08;
const REG_QUEUE_SIZE: u16 = 0x0C;
const REG_QUEUE_SEL: u16 = 0x0E;
const REG_QUEUE_NOTIFY: u16 = 0x10;
const REG_STATUS: u16 = 0x12;
const REG_ISR: u16 = 0x13;
const REG_CONFIG: u16 = 0x14;

const QUEUE_SIZE: u16 = 256;
const DESC_F_NEXT: u16 = 1;
const DESC_F_WRITE: u16 = 2;

/// One split virtqueue as the guest laid it out (legacy layout: page frame number, 4 KiB
/// alignment for the used ring).
#[derive(Default)]
pub struct Queue {
    pub pfn: u32,
    last_avail: u16,
    used_idx: u16,
}

/// A descriptor chain taken from the available ring: buffers the device reads, then buffers it
/// writes (guest-physical address, length).
pub struct Chain {
    pub head: u16,
    pub readable: Vec<(u64, u32)>,
    pub writable: Vec<(u64, u32)>,
}

impl Chain {
    /// All readable bytes, concatenated.
    pub fn read_all(&self, vm: &Vm) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.readable.iter().map(|r| r.1 as usize).sum());
        for &(gpa, len) in &self.readable {
            let start = out.len();
            out.resize(start + len as usize, 0);
            let _ = vm.read_mem(gpa, &mut out[start..]);
        }
        out
    }

    /// Copy `data` into the writable buffers in order; returns the bytes written.
    pub fn write_all(&self, vm: &Vm, mut data: &[u8]) -> u32 {
        let mut done = 0;
        for &(gpa, len) in &self.writable {
            if data.is_empty() {
                break;
            }
            let n = data.len().min(len as usize);
            let _ = vm.write_mem(gpa, &data[..n]);
            data = &data[n..];
            done += n as u32;
        }
        done
    }

    pub fn writable_len(&self) -> usize {
        self.writable.iter().map(|w| w.1 as usize).sum()
    }
}

impl Queue {
    fn desc(&self) -> u64 {
        (self.pfn as u64) << 12
    }
    fn avail(&self) -> u64 {
        self.desc() + 16 * QUEUE_SIZE as u64
    }
    fn used(&self) -> u64 {
        (self.avail() + 4 + 2 * QUEUE_SIZE as u64 + 2).next_multiple_of(4096)
    }
    pub fn ready(&self) -> bool {
        self.pfn != 0
    }

    fn read_u16(vm: &Vm, gpa: u64) -> u16 {
        let mut b = [0u8; 2];
        let _ = vm.read_mem(gpa, &mut b);
        u16::from_le_bytes(b)
    }

    /// Next chain the guest made available, if any.
    pub fn pop(&mut self, vm: &Vm) -> Option<Chain> {
        if !self.ready() {
            return None;
        }
        let avail_idx = Self::read_u16(vm, self.avail() + 2);
        if avail_idx == self.last_avail {
            return None;
        }
        let slot = self.last_avail % QUEUE_SIZE;
        let head = Self::read_u16(vm, self.avail() + 4 + 2 * slot as u64);
        self.last_avail = self.last_avail.wrapping_add(1);
        let mut chain = Chain { head, readable: Vec::new(), writable: Vec::new() };
        let mut i = head;
        for _ in 0..QUEUE_SIZE {
            let mut d = [0u8; 16];
            let _ = vm.read_mem(self.desc() + 16 * (i % QUEUE_SIZE) as u64, &mut d);
            let addr = u64::from_le_bytes(d[0..8].try_into().unwrap());
            let len = u32::from_le_bytes(d[8..12].try_into().unwrap());
            let flags = u16::from_le_bytes(d[12..14].try_into().unwrap());
            let next = u16::from_le_bytes(d[14..16].try_into().unwrap());
            if flags & DESC_F_WRITE != 0 {
                chain.writable.push((addr, len));
            } else {
                chain.readable.push((addr, len));
            }
            if flags & DESC_F_NEXT == 0 {
                break;
            }
            i = next;
        }
        Some(chain)
    }

    /// Give a chain back to the guest with `len` bytes written into it.
    pub fn push_used(&mut self, vm: &Vm, head: u16, len: u32) {
        let slot = self.used_idx % QUEUE_SIZE;
        let mut e = [0u8; 8];
        e[0..4].copy_from_slice(&(head as u32).to_le_bytes());
        e[4..8].copy_from_slice(&len.to_le_bytes());
        let _ = vm.write_mem(self.used() + 4 + 8 * slot as u64, &e);
        self.used_idx = self.used_idx.wrapping_add(1);
        let _ = vm.write_mem(self.used() + 2, &self.used_idx.to_le_bytes());
    }
}

/// What a virtio device type implements; the transport does the rest.
pub trait Backend: Send {
    /// Virtio device ID: 1 network, 2 block, 4 entropy.
    fn device_id(&self) -> u16;
    fn features(&self) -> u32;
    /// The device-specific configuration space.
    fn config(&self) -> Vec<u8>;
    fn num_queues(&self) -> usize;
    /// The guest notified queue `q`. Returns true if any used ring changed.
    fn notify(&mut self, vm: &Vm, q: usize, queues: &mut [Queue]) -> bool;
    /// Work not started by the guest (received packets). Returns true if any used ring changed.
    fn poll(&mut self, _vm: &Vm, _queues: &mut [Queue]) -> bool {
        false
    }
    /// The device was reset by the guest.
    fn reset(&mut self) {}
}

/// A virtio device on the legacy PCI transport.
pub struct VirtioPci {
    pub backend: Box<dyn Backend>,
    pub io_base: u16,
    pub irq: u8,
    queues: Vec<Queue>,
    sel: u16,
    status: u8,
    guest_features: u32,
    isr: u8,
    /// An interrupt to deliver (edge): set when a used ring changes.
    pub pending: bool,
    /// BAR0 sizing in progress (the guest wrote all ones).
    bar_probe: bool,
}

pub const IO_SIZE: u16 = 0x40;

impl VirtioPci {
    pub fn new(backend: Box<dyn Backend>, io_base: u16, irq: u8) -> Self {
        let n = backend.num_queues();
        VirtioPci {
            backend,
            io_base,
            irq,
            queues: (0..n).map(|_| Queue::default()).collect(),
            sel: 0,
            status: 0,
            guest_features: 0,
            isr: 0,
            pending: false,
            bar_probe: false,
        }
    }

    pub fn owns_port(&self, port: u16) -> bool {
        (self.io_base..self.io_base + IO_SIZE).contains(&port)
    }

    /// PCI config dword `reg` of this function.
    pub fn config_read(&self, reg: u8) -> u32 {
        let id = self.backend.device_id();
        match reg {
            0x00 => (0x1000 + id as u32 - 1) << 16 | VENDOR as u32, // transitional device ID
            0x04 => 0x0000_0001,                                     // I/O space enabled
            0x08 => {
                let class: u32 = match id {
                    1 => 0x02_00_00, // network controller, Ethernet
                    2 => 0x01_80_00, // mass storage, other
                    _ => 0xFF_00_00, // unassigned
                };
                class << 8
            }
            0x10 => {
                if self.bar_probe {
                    !(IO_SIZE as u32 - 1) | 1
                } else {
                    self.io_base as u32 | 1
                }
            }
            0x2C => (id as u32) << 16 | VENDOR as u32, // subsystem: the virtio device ID
            0x3C => 0x0100 | self.irq as u32,          // INTA#, line
            _ => 0,
        }
    }

    pub fn config_write(&mut self, reg: u8, value: u32) {
        if reg == 0x10 {
            // BAR0: all ones asks for the size; anything else is an address (kept as assigned).
            self.bar_probe = value == 0xFFFF_FFFF;
            if !self.bar_probe && value & !3 != 0 {
                self.io_base = (value & 0xFFFC) as u16;
            }
        }
    }

    pub fn io_read(&mut self, port: u16, size: u32) -> u32 {
        let off = port - self.io_base;
        let q = self.queues.get(self.sel as usize);
        match off {
            REG_DEVICE_FEATURES => self.backend.features(),
            REG_GUEST_FEATURES => self.guest_features,
            REG_QUEUE_PFN => q.map_or(0, |q| q.pfn),
            REG_QUEUE_SIZE => if q.is_some() { QUEUE_SIZE as u32 } else { 0 },
            REG_QUEUE_SEL => self.sel as u32,
            REG_STATUS => self.status as u32,
            REG_ISR => {
                let v = self.isr;
                self.isr = 0; // reading clears it (and deasserts the line)
                v as u32
            }
            o if o >= REG_CONFIG => {
                let cfg = self.backend.config();
                let i = (o - REG_CONFIG) as usize;
                let mut v = 0u32;
                for b in 0..size as usize {
                    v |= (*cfg.get(i + b).unwrap_or(&0) as u32) << (8 * b);
                }
                v
            }
            _ => 0,
        }
    }

    /// Returns true if an interrupt became pending.
    pub fn io_write(&mut self, vm: &Vm, port: u16, value: u32) -> bool {
        let off = port - self.io_base;
        match off {
            REG_GUEST_FEATURES => self.guest_features = value,
            REG_QUEUE_PFN => {
                if let Some(q) = self.queues.get_mut(self.sel as usize) {
                    *q = Queue { pfn: value, ..Default::default() };
                }
            }
            REG_QUEUE_SEL => self.sel = value as u16,
            REG_QUEUE_NOTIFY => {
                let q = value as usize;
                if q < self.queues.len() && self.backend.notify(vm, q, &mut self.queues) {
                    return self.raise();
                }
            }
            REG_STATUS => {
                self.status = value as u8;
                if value == 0 {
                    // Reset: forget the queues.
                    for q in &mut self.queues {
                        *q = Queue::default();
                    }
                    self.isr = 0;
                    self.guest_features = 0;
                    self.backend.reset();
                }
            }
            _ => {}
        }
        false
    }

    /// Background work (e.g. received packets).
    pub fn poll(&mut self, vm: &Vm) -> bool {
        if self.status & 4 == 0 {
            return false; // DRIVER_OK not set yet
        }
        if self.backend.poll(vm, &mut self.queues) {
            return self.raise();
        }
        false
    }

    fn raise(&mut self) -> bool {
        self.isr |= 1;
        self.pending = true;
        true
    }
}

// ---- virtio-blk: a disk image file on Iskra -------------------------------------------------

pub struct Block {
    file: File,
    sectors: u64,
    read_only: bool,
}

impl Block {
    /// Opens it so that the guest cannot write to it, whatever the file's mode.
    pub fn open_read_only(path: &str) -> std::io::Result<Self> {
        let file = File::open(path)?;
        let sectors = file.metadata()?.len() / 512;
        Ok(Block { file, sectors, read_only: true })
    }
    pub fn open(path: &str) -> std::io::Result<Self> {
        let (file, read_only) = match std::fs::OpenOptions::new().read(true).write(true).open(path) {
            Ok(f) => (f, false),
            Err(_) => (File::open(path)?, true),
        };
        let sectors = file.metadata()?.len() / 512;
        Ok(Block { file, sectors, read_only })
    }
}

const BLK_T_IN: u32 = 0;
const BLK_T_OUT: u32 = 1;
const BLK_T_FLUSH: u32 = 4;
const BLK_T_GET_ID: u32 = 8;
const BLK_F_RO: u32 = 1 << 5;
const BLK_F_FLUSH: u32 = 1 << 9;

impl Backend for Block {
    fn device_id(&self) -> u16 {
        2
    }
    fn features(&self) -> u32 {
        BLK_F_FLUSH | if self.read_only { BLK_F_RO } else { 0 }
    }
    fn config(&self) -> Vec<u8> {
        self.sectors.to_le_bytes().to_vec() // capacity in 512-byte sectors
    }
    fn num_queues(&self) -> usize {
        1
    }
    fn notify(&mut self, vm: &Vm, _q: usize, queues: &mut [Queue]) -> bool {
        let mut any = false;
        while let Some(chain) = queues[0].pop(vm) {
            let req = chain.read_all(vm);
            let (kind, sector) = if req.len() >= 16 {
                (u32::from_le_bytes(req[0..4].try_into().unwrap()), u64::from_le_bytes(req[8..16].try_into().unwrap()))
            } else {
                (u32::MAX, 0)
            };
            // The last writable byte is the status; the writable bytes before it receive data.
            let status_at = chain.writable.last().map(|&(a, l)| a + l as u64 - 1);
            let mut written = 0u32;
            let ok = match kind {
                BLK_T_IN => {
                    let want = chain.writable_len().saturating_sub(1);
                    let mut buf = vec![0u8; want];
                    let r = self.file.seek(SeekFrom::Start(sector * 512)).and_then(|_| self.file.read_exact(&mut buf));
                    if r.is_ok() {
                        // Fill the data buffers (all writable bytes except the status).
                        let mut rest = &buf[..];
                        for &(gpa, len) in &chain.writable {
                            let n = (len as usize).min(rest.len());
                            if n == 0 {
                                break;
                            }
                            let _ = vm.write_mem(gpa, &rest[..n]);
                            rest = &rest[n..];
                        }
                        written = want as u32;
                    }
                    r.is_ok()
                }
                BLK_T_OUT if !self.read_only => {
                    let data = &req[16..];
                    self.file.seek(SeekFrom::Start(sector * 512)).and_then(|_| self.file.write_all(data)).is_ok()
                }
                BLK_T_FLUSH => self.file.sync_data().is_ok(),
                BLK_T_GET_ID => {
                    let id = b"iskra-vblk";
                    let mut rest = &id[..];
                    for &(gpa, len) in &chain.writable {
                        let n = (len as usize).min(rest.len());
                        let _ = vm.write_mem(gpa, &rest[..n]);
                        rest = &rest[n..];
                    }
                    written = id.len() as u32;
                    true
                }
                _ => false,
            };
            if let Some(at) = status_at {
                // VIRTIO_BLK_S_OK 0, IOERR 1, UNSUPP 2.
                let known = matches!(kind, BLK_T_IN | BLK_T_OUT | BLK_T_FLUSH | BLK_T_GET_ID);
                let _ = vm.write_mem(at, &[if ok { 0 } else if known { 1 } else { 2 }]);
            }
            queues[0].push_used(vm, chain.head, written + 1);
            any = true;
        }
        any
    }
}

// ---- virtio-rng: entropy from Iskra's /scheme/rand ------------------------------------------

pub struct Entropy {
    source: Option<File>,
}

impl Entropy {
    pub fn new() -> Self {
        Entropy { source: File::open("/scheme/rand").or_else(|_| File::open("/dev/urandom")).ok() }
    }
}

impl Backend for Entropy {
    fn device_id(&self) -> u16 {
        4
    }
    fn features(&self) -> u32 {
        0
    }
    fn config(&self) -> Vec<u8> {
        Vec::new()
    }
    fn num_queues(&self) -> usize {
        1
    }
    fn notify(&mut self, vm: &Vm, _q: usize, queues: &mut [Queue]) -> bool {
        let mut any = false;
        while let Some(chain) = queues[0].pop(vm) {
            let mut buf = vec![0u8; chain.writable_len().min(4096)];
            if let Some(src) = self.source.as_mut() {
                let _ = src.read_exact(&mut buf);
            }
            let n = chain.write_all(vm, &buf);
            queues[0].push_used(vm, chain.head, n);
            any = true;
        }
        any
    }
}
