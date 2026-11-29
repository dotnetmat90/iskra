//! Local APICs for SMP guests: one x2APIC per vCPU, reached through MSRs (x2APIC mode is on from
//! reset, so the guest never needs the xAPIC MMIO page, which this VMM cannot decode), with
//! interrupt priorities and EOI, inter-processor interrupts, INIT/SIPI to start the other CPUs,
//! and the timer (TSC-deadline, one-shot, periodic). Plus the MP table that tells Linux (booted
//! with `acpi=off`) how many CPUs there are.
//!
//! Without an IOAPIC the 8259 pair stays the interrupt controller of the first vCPU (Linux puts
//! its LINT0 in ExtINT, "virtual wire" mode), so device interrupts go to vCPU 0 as before.
//!
//! References: Intel SDM vol. 3A chapter 11 (APIC), the MultiProcessor Specification 1.4;
//! FreeBSD bhyve's vlapic.c for the model's shape.

use std::arch::x86_64::_rdtsc;

pub const MSR_APIC_BASE: u32 = 0x1B;
pub const MSR_TSC_DEADLINE: u32 = 0x6E0;
pub const APIC_ADDR: u32 = 0xFEE0_0000;

/// Where a vCPU is in its startup.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Start {
    Running,
    /// Application processor waiting for INIT, then SIPI.
    WaitInit,
    WaitSipi,
    /// Start in real mode at `vector << 12`.
    Sipi(u8),
}

/// An inter-processor interrupt the guest asked for (an ICR write).
#[derive(Clone, Copy, Debug)]
pub struct Ipi {
    pub vector: u8,
    /// Delivery mode: 0 fixed, 1 lowest priority, 4 NMI, 5 INIT, 6 start-up.
    pub mode: u32,
    pub level_assert: bool,
    pub logical: bool,
    /// 0 none (use `dest`), 1 self, 2 all including self, 3 all excluding self.
    pub shorthand: u32,
    pub dest: u32,
}

pub struct Lapic {
    pub id: u32,
    pub bsp: bool,
    irr: [u64; 4],
    isr: [u64; 4],
    tpr: u32,
    svr: u32,
    lvt_timer: u32,
    /// CMCI, thermal, performance, LINT0, LINT1, error (MSRs 0x82F, 0x833-0x837).
    lvt: [u32; 6],
    esr: u32,
    /// TSC-deadline mode: arm time in TSC ticks, 0 = disarmed.
    tsc_deadline: u64,
    /// One-shot/periodic modes: initial count, divide value, TSC at the (re)start.
    init_count: u32,
    tdcr: u32,
    count_start: u64,
    pub start: Start,
    /// Something happened that the vCPU's thread must look at (it may be halted).
    pub kicked: bool,
}

const LVT_MASKED: u32 = 1 << 16;

impl Lapic {
    pub fn new(id: u32, bsp: bool) -> Self {
        Lapic {
            id,
            bsp,
            irr: [0; 4],
            isr: [0; 4],
            tpr: 0,
            svr: 0xFF,
            lvt_timer: LVT_MASKED,
            lvt: [LVT_MASKED; 6],
            esr: 0,
            tsc_deadline: 0,
            init_count: 0,
            tdcr: 0,
            count_start: 0,
            start: if bsp { Start::Running } else { Start::WaitInit },
            kicked: false,
        }
    }

    fn highest(a: &[u64; 4]) -> Option<u8> {
        (0..4).rev().find(|&w| a[w] != 0).map(|w| (w * 64 + 63 - a[w].leading_zeros() as usize) as u8)
    }

    /// Software-enabled (SVR bit 8).
    pub fn enabled(&self) -> bool {
        self.svr & 0x100 != 0
    }

    /// Mark `vector` pending.
    pub fn raise(&mut self, vector: u8) {
        if vector >= 16 {
            self.irr[vector as usize / 64] |= 1 << (vector % 64);
        }
    }

    /// "isr <vec> irr <vec> tpr <n>" for debugging.
    pub fn summary(&self) -> String {
        format!(
            "isr {:?} irr {:?} tpr {:#x} svr {:#x} timer {:?}",
            Self::highest(&self.isr),
            Self::highest(&self.irr),
            self.tpr,
            self.svr,
            self.next_timer().map(|t| t as i64 - unsafe { _rdtsc() } as i64)
        )
    }

    pub fn in_service(&self) -> bool {
        self.isr.iter().any(|w| *w != 0)
    }

    /// The highest pending vector the guest would accept now (above the task priority).
    fn deliverable(&self) -> Option<u8> {
        let v = Self::highest(&self.irr)?;
        (self.enabled() && (v >> 4) as u32 > (self.tpr >> 4) & 0xF).then_some(v)
    }

    /// Something to wake a halted vCPU for.
    pub fn has_pending(&self) -> bool {
        self.deliverable().is_some()
    }

    /// The vector to inject now, moved from IRR to ISR. One at a time: nothing is injected while
    /// another vector is in service, so a delivery the kernel still holds is never replaced.
    pub fn take_deliverable(&mut self) -> Option<u8> {
        if self.in_service() {
            return None;
        }
        let v = self.deliverable()?;
        self.irr[v as usize / 64] &= !(1 << (v % 64));
        self.isr[v as usize / 64] |= 1 << (v % 64);
        Some(v)
    }

    fn eoi(&mut self) {
        if let Some(v) = Self::highest(&self.isr) {
            self.isr[v as usize / 64] &= !(1 << (v % 64));
        }
    }

    fn timer_mode(&self) -> u32 {
        (self.lvt_timer >> 17) & 3
    }

    /// TSC ticks per timer count (TDCR; the timer counts at the TSC rate divided).
    fn divide(&self) -> u64 {
        let v = (self.tdcr & 3) | ((self.tdcr >> 1) & 4);
        if v == 7 { 1 } else { 2 << v }
    }

    /// When the timer fires next (TSC), if armed.
    pub fn next_timer(&self) -> Option<u64> {
        if self.lvt_timer & LVT_MASKED != 0 {
            return None;
        }
        match self.timer_mode() {
            2 => (self.tsc_deadline != 0).then_some(self.tsc_deadline),
            _ => (self.init_count != 0).then(|| self.count_start + self.init_count as u64 * self.divide()),
        }
    }

    /// Fire the timer if it is due; returns true if it did.
    pub fn check_timer(&mut self, now: u64) -> bool {
        let Some(due) = self.next_timer() else { return false };
        if now < due {
            return false;
        }
        self.raise(self.lvt_timer as u8);
        match self.timer_mode() {
            2 => self.tsc_deadline = 0,
            1 => self.count_start = now, // periodic: start the next period
            _ => self.init_count = 0,
        }
        true
    }

    fn ldr(&self) -> u32 {
        ((self.id >> 4) << 16) | (1 << (self.id & 0xF))
    }

    /// Does an IPI addressed to `dest` (physical or logical) reach this APIC?
    pub fn matches(&self, logical: bool, dest: u32) -> bool {
        if logical {
            let ldr = self.ldr();
            dest >> 16 == ldr >> 16 && dest & ldr & 0xFFFF != 0
        } else {
            dest == self.id || dest == 0xFFFF_FFFF
        }
    }

    /// RDMSR of an APIC MSR; None if `msr` is not one.
    pub fn read_msr(&self, msr: u32) -> Option<u64> {
        let words = |a: &[u64; 4], i: u32| (a[i as usize / 2] >> (32 * (i % 2))) & 0xFFFF_FFFF;
        Some(match msr {
            MSR_APIC_BASE => APIC_ADDR as u64 | (1 << 11) | (1 << 10) | (self.bsp as u64) << 8,
            MSR_TSC_DEADLINE => self.tsc_deadline,
            0x802 => self.id as u64,
            0x803 => 0x0005_0014, // version 0x14, 6 LVT entries
            0x808 => self.tpr as u64,
            0x80A => {
                let isrv = Self::highest(&self.isr).map_or(0, |v| v as u32 & 0xF0);
                self.tpr.max(isrv) as u64
            }
            0x80D => self.ldr() as u64,
            0x80F => self.svr as u64,
            0x810..=0x817 => words(&self.isr, msr - 0x810),
            0x818..=0x81F => 0, // TMR: all edge-triggered
            0x820..=0x827 => words(&self.irr, msr - 0x820),
            0x828 => self.esr as u64,
            0x82F => self.lvt[0] as u64,
            0x832 => self.lvt_timer as u64,
            0x833..=0x837 => self.lvt[(msr - 0x833 + 1) as usize] as u64,
            0x838 => self.init_count as u64,
            0x839 => {
                if self.init_count == 0 || self.timer_mode() == 2 {
                    0
                } else {
                    let elapsed = (unsafe { _rdtsc() }.saturating_sub(self.count_start)) / self.divide();
                    (self.init_count as u64).saturating_sub(elapsed)
                }
            }
            0x83E => self.tdcr as u64,
            0x800..=0x8FF => 0,
            _ => return None,
        })
    }

    /// WRMSR of an APIC MSR. Returns Some(Some(ipi)) for an ICR write, Some(None) for other APIC
    /// MSRs, None if `msr` is not one.
    pub fn write_msr(&mut self, msr: u32, value: u64) -> Option<Option<Ipi>> {
        let v32 = value as u32;
        match msr {
            MSR_APIC_BASE => {} // stays enabled, x2APIC
            MSR_TSC_DEADLINE => self.tsc_deadline = value,
            0x808 => self.tpr = v32 & 0xFF,
            0x80B => self.eoi(),
            0x80F => self.svr = v32 & 0x1FF,
            0x828 => self.esr = 0,
            0x82F => self.lvt[0] = v32,
            0x830 => {
                return Some(Some(Ipi {
                    vector: v32 as u8,
                    mode: (v32 >> 8) & 7,
                    logical: v32 & (1 << 11) != 0,
                    level_assert: v32 & (1 << 14) != 0,
                    shorthand: (v32 >> 18) & 3,
                    dest: (value >> 32) as u32,
                }))
            }
            0x832 => {
                if (v32 >> 17) & 3 != self.timer_mode() {
                    self.tsc_deadline = 0;
                    self.init_count = 0;
                }
                self.lvt_timer = v32;
            }
            0x833..=0x837 => self.lvt[(msr - 0x833 + 1) as usize] = v32,
            0x838 => {
                self.init_count = v32;
                self.count_start = unsafe { _rdtsc() };
            }
            0x83E => self.tdcr = v32 & 0xB,
            0x83F => self.raise(v32 as u8), // SELF IPI
            0x800..=0x8FF => {}
            _ => return None,
        }
        Some(None)
    }

    /// Take an INIT or start-up IPI. Returns true if the vCPU's thread must act on it.
    pub fn startup(&mut self, ipi: &Ipi) -> bool {
        match (ipi.mode, self.start) {
            (5, Start::WaitInit) if ipi.level_assert => {
                self.start = Start::WaitSipi;
                false
            }
            (6, Start::WaitSipi) => {
                self.start = Start::Sipi(ipi.vector);
                true
            }
            _ => false, // INIT deassert, repeated SIPI, INIT of a running CPU: ignored
        }
    }
}

/// The MP floating pointer (at `at`) and configuration table (right after it) for `n` CPUs with
/// APIC IDs 0..n, CPU 0 the bootstrap processor. `signature` and `features` are CPUID 1's EAX
/// and EDX. No IOAPIC: LINT0 is ExtINT (the 8259s), LINT1 NMI.
pub fn mp_table(at: u32, n: u32, signature: u32, features: u32) -> Vec<u8> {
    let mut cfg = Vec::new();
    cfg.extend_from_slice(b"PCMP");
    cfg.extend_from_slice(&[0, 0, 4, 0]); // length (later), spec 1.4, checksum (later)
    cfg.extend_from_slice(b"ISKRA   ");
    cfg.extend_from_slice(b"ISKRA VMM   ");
    cfg.extend_from_slice(&[0; 4]); // OEM table
    cfg.extend_from_slice(&[0; 2]);
    let count = n + 1 + 2;
    cfg.extend_from_slice(&(count as u16).to_le_bytes());
    cfg.extend_from_slice(&APIC_ADDR.to_le_bytes());
    cfg.extend_from_slice(&[0; 4]); // extended table length, checksum, reserved
    for id in 0..n {
        let flags = 1 | if id == 0 { 2 } else { 0 }; // enabled, BSP
        cfg.extend_from_slice(&[0, id as u8, 0x14, flags]);
        cfg.extend_from_slice(&signature.to_le_bytes());
        cfg.extend_from_slice(&features.to_le_bytes());
        cfg.extend_from_slice(&[0; 8]);
    }
    cfg.extend_from_slice(&[1, 0]);
    cfg.extend_from_slice(b"ISA   ");
    // Local interrupt assignments: LINT0 ExtINT, LINT1 NMI, on every APIC (0xFF).
    cfg.extend_from_slice(&[4, 3, 0, 0, 0, 0, 0xFF, 0]);
    cfg.extend_from_slice(&[4, 1, 0, 0, 0, 0, 0xFF, 1]);
    let len = cfg.len() as u16;
    cfg[4..6].copy_from_slice(&len.to_le_bytes());
    cfg[7] = checksum(&cfg);

    let mut fp = Vec::new();
    fp.extend_from_slice(b"_MP_");
    fp.extend_from_slice(&(at + 16).to_le_bytes());
    fp.extend_from_slice(&[1, 4, 0, 0, 0, 0, 0, 0]); // 16 bytes, spec 1.4, checksum, no default config
    fp[10] = checksum(&fp);
    fp.extend_from_slice(&cfg);
    fp
}

fn checksum(b: &[u8]) -> u8 {
    0u8.wrapping_sub(b.iter().fold(0u8, |a, x| a.wrapping_add(*x)))
}
