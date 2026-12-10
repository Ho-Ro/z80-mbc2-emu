use chrono::{DateTime, Local, Datelike, Timelike};

use iz80::Machine;

use super::filesystem::FileSystem;

#[cfg(windows)]
use super::console_windows::Console;
#[cfg(unix)]
use super::console_unix::Console;

const RAM_SIZE: usize = 512*1024;

const OPCODE_NO_OP: u8 = 0xff;

const RST_38H: u8 = 0xff;

// Disk opcodes that use or move the shared file position / selection.
const OPCODE_SELDISK: u8 = 0x09;
const OPCODE_SELTRACK: u8 = 0x0a;
const OPCODE_SELSECT: u8 = 0x0b;
const OPCODE_WRITESECT: u8 = 0x0c;
const OPCODE_READSECT: u8 = 0x86;
const OPCODE_SDMOUNT: u8 = 0x87;

fn is_disk_transfer(opcode: u8) -> bool {
    opcode == OPCODE_WRITESECT || opcode == OPCODE_READSECT
}

fn is_disk_opcode(opcode: u8) -> bool {
    matches!(opcode,
        OPCODE_SELDISK | OPCODE_SELTRACK | OPCODE_SELSECT |
        OPCODE_WRITESECT | OPCODE_READSECT | OPCODE_SDMOUNT)
}

const INT_RX_MASK: u8 = 1;
const INT_SYS_TICK_MASK: u8 = 2;
const SYS_TICK_MS: u8 = 100;

pub struct Mbc2Machine {
    mem: [u8; RAM_SIZE],
    disk_set: u8,

    bank: u8,
    opcode: u8,
    opcode_user: u8,
    last_rx_is_empty: bool,
    io_byte_count: u32,
    io_byte_count_user: u32,
    track_sel_lo: u8,
    last_time: DateTime<Local>,
    pub quit: bool,

    con: Console,
    fs: FileSystem, 

    user_led: bool,
    gpio_a: u8,
    gpio_b: u8,
    io_dir_a: u8,
    io_dir_b: u8,
    ggpu_a: u8,
    ggpu_b: u8,

    pub int_raised: bool,
    int_status: u8,
    int_vector: u8,
    rx_done: bool,
    pub int_rx: bool,
    pub int_sys_tick: bool,
    sys_tick_time: u8,
    sys_tick_elapsed: u32,

    cpm_warm_boot: bool,
    spp: bool,
    spp_fd: bool,

    pub trace: bool,

    verbosity: u8,
}

impl Mbc2Machine {
    pub fn new() -> Mbc2Machine {
        Mbc2Machine {
            mem: [0; RAM_SIZE],
            disk_set: 0xff,
            bank: 0,
            opcode: OPCODE_NO_OP,
            opcode_user: OPCODE_NO_OP,
            last_rx_is_empty: false,
            io_byte_count: 0,
            io_byte_count_user: 0,
            track_sel_lo: 0,
            last_time: Local::now(),
            quit: false,

            con: Console::new(),
            fs: FileSystem::new(),

            user_led: false,
            gpio_a: 0,
            gpio_b: 0,
            io_dir_a: 0,
            io_dir_b: 0,
            ggpu_a: 0,
            ggpu_b: 0,

            int_raised: false,
            int_status: 0,
            int_vector: RST_38H, // as on the IOS at reset
            rx_done: true,
            int_rx: false,
            int_sys_tick: false,
            sys_tick_time: SYS_TICK_MS, // IOS default systick period in ms
            sys_tick_elapsed: 0,

            cpm_warm_boot: false,
            spp: false,
            spp_fd: false,

            trace: false,

            verbosity: 0,
        }
    }

    pub fn set_disk_set(&mut self, disk_set: u8) {
        self.disk_set = disk_set;
    }

    fn store_opcode(&mut self, value: u8) {
        // Same rules as the real IOS (IOS-Z80-MBC2-NG.ino, restoreIoContext):
        // a stored 0xFF aborts and drops any saved context.  A pending
        // operation is suspended so it can resume after the new one, except
        // when a new disk op would move the WRITESECT/READSECT shared state
        // (file position, track/sector selection); that transfer is dropped.
        if value == OPCODE_NO_OP
                || (is_disk_transfer(self.opcode) && is_disk_opcode(value)) {
            self.opcode_user = OPCODE_NO_OP;
            self.io_byte_count_user = 0;
        } else if self.opcode != OPCODE_NO_OP {
            self.opcode_user = self.opcode;
            self.io_byte_count_user = self.io_byte_count;
        }
        self.opcode = value;
        self.io_byte_count = 0;
    }

    fn restore_opcode(&mut self) {
        // Restore the saved context, if any, and pop it: the resumed
        // operation will restore OPCODE_NO_OP when it completes instead of
        // restoring itself forever.
        self.opcode = self.opcode_user;
        self.io_byte_count = self.io_byte_count_user;
        self.opcode_user = OPCODE_NO_OP;
        self.io_byte_count_user = 0;
    }

    fn decode_address(&self, address: u16) -> usize {
        let a15 = (address & 0x8000) != 0;
        let base = (address & 0x7fff) as usize;
        if a15 {
            // Upper addresses, fixed from 0x0_8000 to 0x0_FFFF
            return address as usize
        } else {
            // Lower addresses
            return match self.bank {
                0 => base, //from 0x0_0000 to 0x0_7FFF
                1 => base + 0x1_0000, //from 0x1_0000 to 0x1_7FFF
                2 => base + 0x1_8000, //from 0x1_8000 to 0x1_FFFF
                3 => base + 0x2_0000, //from 0x2_0000 to 0x2_7FFF
                4 => base + 0x2_8000, //from 0x2_8000 to 0x2_FFFF
                5 => base + 0x3_0000, //from 0x3_0000 to 0x3_7FFF
                6 => base + 0x3_8000, //from 0x3_8000 to 0x3_FFFF
                7 => base + 0x4_0000, //from 0x4_0000 to 0x4_7FFF
                8 => base + 0x4_8000, //from 0x4_8000 to 0x4_FFFF
                9 => base + 0x5_0000, //from 0x5_0000 to 0x5_7FFF
                10 => base + 0x5_8000, //from 0x5_8000 to 0x5_FFFF
                11 => base + 0x6_0000, //from 0x6_0000 to 0x6_7FFF
                12 => base + 0x6_8000, //from 0x6_8000 to 0x6_FFFF
                13 => base + 0x7_0000, //from 0x7_0000 to 0x7_7FFF
                14 => base + 0x7_8000, //from 0x7_8000 to 0x7_FFFF
                _ => base, // Default to 0
            }
        }
    }

    pub fn tick_ms(&mut self) {
        if self.int_sys_tick {
            self.sys_tick_elapsed = self.sys_tick_elapsed.saturating_add(1);
            // The IOS does not generate an interrupt while an opcode is
            // being processed.  It also keeps the elapsed time, so the tick
            // is raised as soon as the opcode sequence is finished.
            if self.sys_tick_elapsed >= self.sys_tick_time as u32
                    && self.opcode == OPCODE_NO_OP {
                self.sys_tick_elapsed = 0;
                self.int_status = self.int_status | INT_SYS_TICK_MASK;
                self.int_raised = true;
            }
        }
        if self.int_rx && self.opcode == OPCODE_NO_OP && self.con.status() && self.rx_done {
            self.int_status = self.int_status | INT_RX_MASK;
            self.int_raised = true;
            self.rx_done = false;
        }
    }

    pub fn serial_read(&mut self) -> u8 {
        self.con.read()
    }

    pub fn serial_write(&mut self, byte: u8) {
        self.con.put(byte)
    }
}

impl Machine for Mbc2Machine {
    fn peek(&mut self, address: u16) -> u8 {
        let ram_address = self.decode_address(address);
        //println!("$$$ {:05x}", ram_address);

        self.mem[ram_address]
    }

    fn poke(&mut self, address: u16, value: u8) {
        let ram_address = self.decode_address(address);
        //println!("$$$ {:05x} W", ram_address);

        self.mem[ram_address] = value;
    }

    fn port_out(&mut self, address: u16, value: u8) {
        // println!("OUT({:04x}, {:02x})", address, value);
        let a0 = (address & 1) == 1;
        if a0 {
            // Store opcode
            self.store_opcode(value);
        } else {
            let executed_opcode = self.opcode;
            let mut implemented = true;
            match self.opcode {
                0x00 => { // USER LED
                    let on = value & 1 != 0;
                    if on != self.user_led {
                        self.user_led = on;
                        // LED status: '*' = on, 'o' = off.
                        self.con.put(if on { b'*' } else { b'o' });
                        self.con.put(8); // and back one char
                    }
                },
                0x01 => self.con.put(value), // SERIAL TX
                0x03 => self.gpio_a = value, // GPIOA WRITE
                0x04 => self.gpio_b = value, // GPIOB WRITE
                0x05 => self.io_dir_a = value, // IODIRA WRITE
                0x06 => self.io_dir_b = value, // IODIRB WRITE
                0x07 => self.ggpu_a = value, // GGPUAA WRITE
                0x08 => self.ggpu_b = value, // GGPUAB WRITE
                0x09 => self.fs.select_disk(self.disk_set, value), // SELDISK
                0x0a => { // SELTRACK
                    if self.io_byte_count == 0 {
                        self.track_sel_lo = value;
                        self.io_byte_count += 1
                    } else {
                        let track: u16 = ((value as u16) << 8) + self.track_sel_lo as u16;
                        self.fs.select_track(track);
                        self.restore_opcode();
                    }
                }
                0x0b => self.fs.select_sector(value), // SELSECT
                0x0c => { // WRITESECT
                    if self.io_byte_count == 0 {
                        self.fs.seek();
                    }

                    self.fs.write(value);
                    self.io_byte_count += 1;
                    if self.io_byte_count >= 512 {
                        self.restore_opcode();
                    }
                }
                0x0d => { // SETBANK
                    if value <= 14 { // 512 KB memory setup with 1 common and 15 banks
                        self.bank = value
                    }
                },
                0x0e => { // SETIRQ
                    //   I/O DATA:    D7 D6 D5 D4 D3 D2 D1 D0
                    //               ---------------------------------------------------------
                    //                 X  X  X  X  X  X  X  0    Serial Rx IRQ not enabled
                    //                 X  X  X  X  X  X  X  1    Serial Rx IRQ enabled
                    //                 X  X  X  X  X  X  0  X    Systick IRQ not enabled
                    //                 X  X  X  X  X  X  1  X    Systick IRQ enabled
                    self.int_rx = value & INT_RX_MASK != 0;
                    self.int_sys_tick = value & INT_SYS_TICK_MASK != 0;
                },
                0x0f => { // SETTICK
                    if value > 0 {
                        self.sys_tick_time = value;
                    }
                },
                0x10 => { // SETOPT
                    self.cpm_warm_boot = value & 1 != 0;
                },
                0x11 => { // SETSPP
                    self.spp = true;
                    self.spp_fd = value & 1 != 0;
                },
                //0x12 => { // WRSPP
                //    // Todo: write value to a printer.out file.
                //},
		0x13 => { // SETVECTOR
		    self.int_vector = value;
		},
		0x20 => { // SIOA TxD
		    println!("SIOA TxD << 0x{:02X}", value);
		},
		0x21 => { // SIOA TxD
		    println!("SIOB TxD << 0x{:02X}", value);
		},
		0x22 => { // SIOA CTRL
		    println!("SIOA CTRL << 0x{:02X}", value);
		},
		0x23 => { // SIOB CTRL
		    println!("SIOB CTRL << 0x{:02X}", value);
		},
		0x7E => { // SET VERBOSITY
		    println!("SET VERBOSITY << {}", value);
		    self.verbosity = value;
		},
                _ => implemented = false,
            }
            if !implemented {
                println!("\t>> {}({:#04x}) not implemented >>",
                    opcode_name(executed_opcode), executed_opcode);
                self.restore_opcode();
                // self.quit = true;
            } else {
                if self.trace
                        && executed_opcode != OPCODE_NO_OP
                        && executed_opcode != 0x01
                        && executed_opcode != 0x0d
                        && (executed_opcode != 0x0c || self.io_byte_count == 1) {
                    println!("\t>> {} (0x{:02X}) -> {} >>",
                        opcode_name(executed_opcode), value, self.fs.get_last_error());
                }

                if executed_opcode != 0x0a && executed_opcode != 0x0c {
                    // All done for the single byte opcodes
                    self.restore_opcode();
                }
            }

        }
    }

    fn port_in(&mut self, address: u16) -> u8 {
        let a0 = (address & 1) == 1;
        if a0 {
            // Serial reception

            // NOTE 1: If there is no input char, a value 0xFF is forced as input char.
            // NOTE 2: The INT_ signal is always reset (set to HIGH) after this I/O operation.
            // NOTE 3: This is the only I/O that do not require any previous STORE OPCODE operation (for fast polling).
            // NOTE 4: A "RX buffer empty" flag and a "Last Rx char was empty" flag are available in the SYSFLAG opcode 
            //         to allow 8 bit I/O.
            self.int_status = self.int_status & !INT_RX_MASK; // Reset the RX signal
            self.int_raised = false;
            self.rx_done = true;

            if self.con.status() {
                let mut ch = self.con.read();
                if ch == 0x1F { // ^_ (Control Underline)
                    ch = self.con.read();
                    if  ch == 0x1F { // ^_^_
                        println!("\nExit Z80-MBC2");
                        // self.con.put( b'\n');
                        self.quit = true; // Exit emulation
                    }
                } else if ch == 0x7F { // Backspace key sends RUB
                    ch = 8
                }
                self.last_rx_is_empty = false;
                ch
            } else {
                // No data available
                self.last_rx_is_empty = true;
                0xff
            }
        } else {
            // Execute opcode
            let executed_opcode = self.opcode;
            let mut implemented = true;
            let value = match self.opcode {
                0x80 => 0, /* not pressed */ // USER KEY
                0x81 => self.gpio_a, // GPIOA READ
                0x82 => self.gpio_b, // GPIOB READ
                0x83 => {
                    // SYSFLAGS (Various system flags for the OS):
                    //     I/O DATA:    D7 D6 D5 D4 D3 D2 D1 D0
                    //                 ---------------------------------------------------------
                    //                   X  X  X  X  X  X  X  0    AUTOEXEC not enabled
                    //                   X  X  X  X  X  X  X  1    AUTOEXEC enabled
                    //                   X  X  X  X  X  X  0  X    DS3231 RTC not found
                    //                   X  X  X  X  X  X  1  X    DS3231 RTC found
                    //                   X  X  X  X  X  0  X  X    Serial RX buffer empty
                    //                   X  X  X  X  X  1  X  X    Serial RX char available
                    //                   X  X  X  X  0  X  X  X    Previous RX char valid
                    //                   X  X  X  X  1  X  X  X    Previous RX char was a "buffer empty" flag
                    //                   X  X  X  0  X  X  X  X    CP/M warm boot message disabled
                    //                   X  X  X  1  X  X  X  X    CP/M warm boot message enabled
                    //
                    // NOTE: Currently only D0-D4 are used
                    let mut sysflags: u8 = 0b0010; // RTC found
                    if self.con.status() {
                        sysflags += 0b0100;
                    }
                    if self.last_rx_is_empty {
                        sysflags += 0b1000;
                    }
                    if self.cpm_warm_boot {
                        sysflags += 0b1_0000;
                    }
		    sysflags += 0b1000_0000; // debug 512kBytes!
                    sysflags
                },
                0x84 => {
                    if self.io_byte_count == 0 {
                        self.last_time = Local::now();
                    }
                    let value = match self.io_byte_count {
                        0 => self.last_time.second() as u8,
                        1 => self.last_time.minute() as u8,
                        2 => self.last_time.hour() as u8,
                        3 => self.last_time.day() as u8,
                        4 => self.last_time.month() as u8,
                        5 => (self.last_time.year() % 100) as u8,
                        6 => 21, // 21º Celsius
                        _ => 0,
                    };
                    self.io_byte_count += 1;
                    if self.io_byte_count >= 7 {
                        self.restore_opcode();
                    }
                    value
                },
                0x85 => self.fs.get_last_error(), // ERRDISK
                0x86 => { // READSECT
                    if self.io_byte_count == 0 {
                        self.fs.seek();
                    }

                    let value = self.fs.read();
                    self.io_byte_count += 1;
                    if self.io_byte_count >= 512 {
                        self.restore_opcode();
                    }
                    value
                }
                0x87 => 0, //SDMOUNT
                0x88 => 255, // ATXBUFF, buffers are never full
                0x89 => { // SYSIRQ
                    //    I/O DATA:    D7 D6 D5 D4 D3 D2 D1 D0
                    //                ---------------------------------------------------------
                    //                  X  X  X  X  X  X  X  0    Serial Rx IRQ not set
                    //                  X  X  X  X  X  X  X  1    Serial Rx IRQ set
                    //                  X  X  X  X  X  X  0  X    Systick IRQ not set
                    //                  X  X  X  X  X  X  1  X    Systick IRQ set
                    let value = self.int_status;
                    self.int_status = 0;
                    value
                },
                0x8A => { // GETSPP
                    //    I/O DATA:  D7 D6 D5 D4 D3 D2 D1 D0
                    //              ---------------------------------------------------------
                    //                0  0  0  0  0  0  0  0    SPP emulation disabled
                    //               D7 D6 D5 D4 D3  0  0  1    SPP emulation enabled
                    //
                    //     bit  | SPP Status line
                    //    ----------------------------------
                    //     D0  | 1 (SPP emulation enabled)
                    //     D1  | 0 (not used)
                    //     D2  | 0 (not used)
                    //     D3  | ACK (active Low) -> 0
                    //     D4  | BUSY (active High) -> 0
                    //     D5  | PAPEREND (active High) -> 0
                    //     D6  | SELECT (active High) -> 1
                    //     D7  | ERROR (active Low) -> 0
                    if self.spp {
                        0b0100_0001 // The pseudo printer is always ready
                    } else {
                        0
                    }
                },
                0x8B => { // RX AVAIL
                    if self.con.status() { 1 } else { 0 }
                },
                0xA0 => { // SIOA RxD
                    println!("SIOA RxD");
                    0xff
                },
                0xA1 => { // SIOB RxD
                    println!("SIOB RxD");
                    0xff
                },
                0xA2 => { // SIOA RxSTAT
                    println!("SIOA RxSTAT");
                    0x0
                },
                0xA3 => { // SIOB RxSTAT
                    println!("SIOB RxSTAT");
                    0x0
                },
                0xA4 => { // SIOA TxSTAT
                    println!("SIOA TxSTAT");
                    0x0
                },
                0xA5 => { // SIOB TxSTAT
                    println!("SIOB TxSTAT");
                    0x0
                },
                0xFE => { // GET VERBOSITY
                    println!("GET VERBOSITY");
                    let value = self.verbosity;
                    value
                },
                _ => {
                    println!("UNKNOWN");
                    implemented = false;
                    0
                }
            };

            if !implemented {
                println!("\t<< {} ({:#04x}) not implemented <<",
                    opcode_name(executed_opcode), executed_opcode);
                self.restore_opcode();
                // self.quit = true;
            } else {
                if self.trace
                        && executed_opcode != OPCODE_NO_OP
                        && executed_opcode != 0x83
                        && (executed_opcode != 0x86 || self.io_byte_count == 1) {
                    println!("\t<< {} -> {:#04x}, {} <<",
                    opcode_name(executed_opcode), value, self.fs.get_last_error());
                }

                if executed_opcode != 0x84 && executed_opcode != 0x86 {
                    // All done for the single byte opcodes
                    self.restore_opcode();
                }
            }
            value
        }
    }

    fn interrupt_ack(&mut self) -> u8 {
        // Interrupt acknowledge cycle.  The IOS resets INT_ here and puts
        // intVector on the data bus: the RST opcode for IM 0, or the low
        // byte of the vector for IM 2.  The SYSIRQ bits stay set so the ISR
        // can still find out what caused the interrupt.
        self.int_raised = false;
        self.int_vector
    }
}

fn opcode_name(opcode: u8) -> &'static str {
    match opcode {
        0x00 => "USER LED",
        0x01 => "SERIAL TX",

        0x03 => "GPIOA W",
        0x04 => "GPIOB W",
        0x05 => "IODIRA W",
        0x06 => "IODIRB W",
        0x07 => "GPPUA W",
        0x08 => "GPPUB W",
        0x09 => "SELDISK",
        0x0A => "SELTRACK",
        0x0B => "SELSECT",
        0x0C => "WRITESECT",
        0x0D => "SETBANK",
        0x0E => "SETIRQ",
        0x0F => "SETTICK",
        0x10 => "SETOPT",
        0x11 => "SETSPP",
        0x12 => "WRSPP",
        0x13 => "SETVECTOR",

        0x20 => "SIOA TxD",
        0x21 => "SIOB TxD",
        0x22 => "SIOA CTRL",
        0x23 => "SIOA CTRL",

        0x7E => "SET VERBOSITY",

        0x80 => "USER KEY",
        0x81 => "GPIOA R",
        0x82 => "GPIOB R",
        0x83 => "SYSFLAGS",
        0x84 => "DATETIME",
        0x85 => "ERRDISK",
        0x86 => "READSECT",
        0x87 => "SDMOUNT",
        0x88 => "ATXBUFF",
        0x89 => "SYSIRQ",
        0x8A => "GETSPP",
        0x8B => "RX AVAIL",

        0xA0 => "SIOA RxD",
        0xA1 => "SIOB RxD",
        0xA2 => "SIOA RxSTAT",
        0xA3 => "SIOB RxSTAT",
        0xA4 => "SIOA TxSTAT",
        0xA5 => "SIOB TxSTAT",

        0xFE => "GET VERBOSITY",
        0xFF => "NO OP",
        _ => "UNKNOWN"
    }
}

#[cfg(test)]
mod opcode_context_tests {
    use super::*;

    fn store(m: &mut Mbc2Machine, opcode: u8) {
        m.port_out(1, opcode);
    }

    #[test]
    fn interrupted_datetime_resumes_and_ends_cleanly() {
        let mut m = Mbc2Machine::new();

        store(&mut m, 0x84); // DATETIME
        for _ in 0..3 {
            m.port_in(0);
        }
        assert_eq!(m.opcode, 0x84);
        assert_eq!(m.io_byte_count, 3);
        assert_eq!(m.opcode_user, OPCODE_NO_OP);

        store(&mut m, 0x89); // SYSIRQ suspends the RTC read
        assert_eq!(m.opcode_user, 0x84);
        assert_eq!(m.io_byte_count_user, 3);

        m.port_in(0); // SYSIRQ completes and pops the saved context
        assert_eq!(m.opcode, 0x84);
        assert_eq!(m.io_byte_count, 3);
        assert_eq!(m.opcode_user, OPCODE_NO_OP);

        for _ in 0..4 {
            m.port_in(0);
        }
        // The 7th byte completes DATETIME: it must not restore itself.
        assert_eq!(m.opcode, OPCODE_NO_OP);
        assert_eq!(m.io_byte_count, 0);
        assert_eq!(m.opcode_user, OPCODE_NO_OP);
    }

    #[test]
    fn disk_transfer_resumes_after_a_non_disk_op() {
        let mut m = Mbc2Machine::new();

        store(&mut m, OPCODE_READSECT);
        m.io_byte_count = 10; // mid-transfer

        store(&mut m, 0x89); // SYSIRQ leaves bufferSD / the file position alone
        assert_eq!(m.opcode_user, OPCODE_READSECT);
        assert_eq!(m.io_byte_count_user, 10);

        m.port_in(0); // SYSIRQ completes and restores the transfer
        assert_eq!(m.opcode, OPCODE_READSECT);
        assert_eq!(m.io_byte_count, 10);
        assert_eq!(m.opcode_user, OPCODE_NO_OP);
    }

    #[test]
    fn disk_transfer_is_aborted_by_a_new_disk_op() {
        let mut m = Mbc2Machine::new();

        store(&mut m, OPCODE_READSECT);
        m.io_byte_count = 10; // mid-transfer

        store(&mut m, OPCODE_WRITESECT); // would move the shared disk state
        assert_eq!(m.opcode_user, OPCODE_NO_OP);
        assert_eq!(m.opcode, OPCODE_WRITESECT);
        assert_eq!(m.io_byte_count, 0);
    }

    #[test]
    fn pending_single_byte_op_is_resumed() {
        let mut m = Mbc2Machine::new();

        store(&mut m, 0x01); // SERIAL TX, not executed yet
        store(&mut m, 0x89); // SYSIRQ: save the pending SERIAL TX
        assert_eq!(m.opcode_user, 0x01);

        m.port_in(0); // SYSIRQ completes and restores SERIAL TX
        assert_eq!(m.opcode, 0x01);
        assert_eq!(m.opcode_user, OPCODE_NO_OP);

        m.port_out(0, b'A'); // the pending character is still sent
        assert_eq!(m.opcode, OPCODE_NO_OP);
        assert_eq!(m.io_byte_count, 0);
    }

    #[test]
    fn explicit_nop_drops_every_saved_context() {
        let mut m = Mbc2Machine::new();

        store(&mut m, 0x84); // DATETIME
        m.io_byte_count = 3;
        store(&mut m, 0x89); // save it
        assert_eq!(m.opcode_user, 0x84);

        store(&mut m, OPCODE_NO_OP); // abort everything
        assert_eq!(m.opcode, OPCODE_NO_OP);
        assert_eq!(m.io_byte_count, 0);
        assert_eq!(m.opcode_user, OPCODE_NO_OP);
        assert_eq!(m.io_byte_count_user, 0);
    }

    #[test]
    fn setvector_is_used_for_the_interrupt_ack() {
        let mut m = Mbc2Machine::new();

        store(&mut m, 0x13); // SETVECTOR
        m.port_out(0, 0x1C);

        assert_eq!(m.int_vector, 0x1C);
        m.int_raised = true;
        assert_eq!(m.interrupt_ack(), 0x1C);
        // The acknowledge cycle drops INT_, like the IOS.
        assert!(!m.int_raised);
        // SYSIRQ must still report the cause to the ISR.
        assert_eq!(m.int_status, 0);
    }

    #[test]
    fn systick_raises_after_the_configured_period() {
        let mut m = Mbc2Machine::new();
        m.int_sys_tick = true;
        m.sys_tick_time = 3;

        m.tick_ms();
        m.tick_ms();
        assert!(!m.int_raised);

        m.tick_ms();
        assert!(m.int_raised);
        assert_eq!(m.int_status & INT_SYS_TICK_MASK, INT_SYS_TICK_MASK);
    }

    #[test]
    fn im2_systick_reaches_the_service_routine() {
        use iz80::Cpu;

        let mut m = Mbc2Machine::new();
        let mut cpu = Cpu::new_z80();

        // IM 2, SETVECTOR 0x10, EI, then idle; vector 0x0010 -> 0x0100.
        let program: [u8; 18] = [
            0xED, 0x5E,             // IM 2
            0x3E, 0x13, 0xD3, 0x01, // LD A,0x13; OUT (1),A  (SETVECTOR)
            0x3E, 0x10, 0xD3, 0x00, // LD A,0x10; OUT (0),A
            0xFB,                   // EI
            0x00, 0x00, 0x00, 0x00, 0x00, // padding
            0x00, 0x01,             // 0x0010: .word 0x0100
        ];
        for (offset, byte) in program.iter().enumerate() {
            m.poke(offset as u16, *byte);
        }
        for (offset, byte) in [0x3E, 0x00, 0xD3, 0x01, // LD A,0x00; OUT (1),A
                               0x3E, 0x01, 0xD3, 0x00] // LD A,1; OUT (0),A
                               .iter().enumerate() {
            m.poke(0x0100 + offset as u16, *byte);
        }
        m.poke(0x0107, 0x76); // HALT

        m.int_sys_tick = true;
        m.sys_tick_time = 1;

        for _ in 0..200 {
            cpu.execute_instruction(&mut m);
            m.tick_ms();
            cpu.signal_interrupt(m.int_raised);
            if m.user_led {
                break;
            }
        }

        assert_eq!(m.int_vector, 0x10);
        assert!(m.user_led, "the IM 2 service routine did not run");
    }
}
