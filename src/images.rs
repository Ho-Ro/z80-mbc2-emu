use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use iz80::Machine;

use super::mbc2_machine::Mbc2Machine;

pub struct ImageDefinition {
    pub id: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub address: u16,
    pub disk_set: u8,
    pub int_rx: bool,
    pub int_sys_tick: bool,
}

const IMAGES_FOLDER: &str = "sd";

static IMAGES: [ImageDefinition; 10] = [
    ImageDefinition {id: "iload", name: "iLoad (built-in Intel-Hex loader)", file: "",
        address: 0x0000, disk_set: 0xff, int_rx: false, int_sys_tick: false},
    ImageDefinition {id: "basic", name: "Basic", file: "basic47.bin",
        address: 0x0000, disk_set: 0xff, int_rx: true, int_sys_tick: false},
    ImageDefinition {id: "forth", name: "Forth", file: "forth13.bin",
        address: 0x0100, disk_set: 0xff, int_rx: false, int_sys_tick: false},
    ImageDefinition {id: "autoboot", name: "Autoboot", file: "autoboot.bin",
        address: 0x0000, disk_set: 0xff, int_rx: false, int_sys_tick: false},
    ImageDefinition {id: "cpm22", name: "CP/M 2.2", file: "cpm22.bin",
        address: 0xD1E0, disk_set: 0, int_rx: false, int_sys_tick: false},
    ImageDefinition {id: "qpm", name: "QP/M 2.71", file: "QPMLDR.BIN",
        address: 0x0080, disk_set: 1, int_rx: false, int_sys_tick: false},
    ImageDefinition {id: "cpm3", name: "CP/M 3.0", file: "CPMLDR.COM",
        address: 0x0100, disk_set: 2, int_rx: false, int_sys_tick: false},
    ImageDefinition {id: "pascal", name: "UCSD Pascal", file: "ucsdldr.bin",
        address: 0x0000, disk_set: 3, int_rx: false, int_sys_tick: false},
    ImageDefinition {id: "collapse", name: "Collapse OS", file: "cos.bin",
        address: 0x0000, disk_set: 4, int_rx: false, int_sys_tick: false},
    ImageDefinition {id: "fuzix", name: "Fuzix OS", file: "fuzix.bin",
        address: 0x0000, disk_set: 6, int_rx: true, int_sys_tick: true},
];

pub enum BootSource {
    Image(&'static ImageDefinition),
    Binary { path: PathBuf, address: u16 },
    Hex { path: PathBuf },
}

pub struct Startup {
    pub source: BootSource,
    pub int_rx: bool,
    pub int_sys_tick: bool,
    pub disk_set: u8,
}

const USAGE_HEAD: &'static str =
"Usage: z80-mbc2-emu [OPTIONS] [IMAGE]

  IMAGE can be:
";

const USAGE_TAIL: &'static str =
"
  or load a program directly:
    --bin FILE       load a raw binary (or an Intel-HEX file if it ends in .hex)
    --hex FILE       load an Intel-HEX file
    --addr ADDRESS   load address for --bin (hex or decimal, default 0x0000)
    --int_rx         enable the serial receive interrupt at startup
    --int_sys_tick   enable the system tick interrupt at startup
    --disk-set N     SD disk set for a directly loaded program (default 0)

Interrupts are off by default when a program is loaded with --bin or --hex.

Download the images from https://cdn.hackaday.io/files/1599736844284832/SD-S220718-R290823-v2.zip into the 'sd' directory.
";

pub fn parse_args() -> Startup {
    let args: Vec<String> = env::args().skip(1).collect();

    if args.is_empty() {
        usage();
        process::exit(1);
    }

    let mut image: Option<&'static ImageDefinition> = None;
    let mut bin: Option<PathBuf> = None;
    let mut hex: Option<PathBuf> = None;
    let mut address: u16 = 0;
    let mut int_rx = false;
    let mut int_sys_tick = false;
    let mut disk_set: u8 = 0;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                usage();
                process::exit(0);
            }
            "--bin" => {
                i += 1;
                let value = require_value(&args, i, "--bin");
                let path = PathBuf::from(value);
                if has_hex_extension(&path) {
                    hex = Some(path);
                } else {
                    bin = Some(path);
                }
            }
            "--hex" => {
                i += 1;
                hex = Some(PathBuf::from(require_value(&args, i, "--hex")));
            }
            "--addr" => {
                i += 1;
                address = parse_u16(require_value(&args, i, "--addr"));
            }
            "--int_rx" | "--int-rx" => int_rx = true,
            "--int_sys_tick" | "--int-sys-tick" => int_sys_tick = true,
            "--disk-set" | "--disk_set" => {
                i += 1;
                disk_set = parse_disk_set(require_value(&args, i, "--disk-set"));
            }
            value if value.starts_with('-') => {
                println!("unknown option '{}'", value);
                usage();
                process::exit(1);
            }
            value => {
                if image.is_some() {
                    println!("more than one IMAGE given ('{}')", value);
                    usage();
                    process::exit(1);
                }
                match find_image(value) {
                    Some(definition) => image = Some(definition),
                    None => {
                        println!("image '{}' not found.", value);
                        usage();
                        process::exit(1);
                    }
                }
            }
        }
        i += 1;
    }

    if bin.is_some() && hex.is_some() {
        println!("use either --bin or --hex, not both");
        process::exit(1);
    }
    if image.is_some() && (bin.is_some() || hex.is_some()) {
        println!("use either an IMAGE or --bin/--hex, not both");
        process::exit(1);
    }

    let source = if let Some(path) = bin {
        BootSource::Binary { path, address }
    } else if let Some(path) = hex {
        BootSource::Hex { path }
    } else if let Some(definition) = image {
        BootSource::Image(definition)
    } else {
        usage();
        process::exit(1);
    };

    Startup {
        source,
        int_rx,
        int_sys_tick,
        disk_set,
    }
}

fn find_image(id: &str) -> Option<&'static ImageDefinition> {
    IMAGES.iter().find(|image| image.id == id
        || (image.id == "iload" && id.eq_ignore_ascii_case("hexload")))
}

fn require_value<'a>(args: &'a [String], index: usize, option: &str) -> &'a str {
    match args.get(index) {
        Some(value) => value,
        None => {
            println!("{} needs a value", option);
            process::exit(1);
        }
    }
}

fn has_hex_extension(path: &Path) -> bool {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension) => extension.eq_ignore_ascii_case("hex"),
        None => false,
    }
}

fn parse_u16(value: &str) -> u16 {
    let parsed = if let Some(hex) = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16)
    } else {
        value.parse::<u16>()
    };
    match parsed {
        Ok(number) => number,
        Err(_) => {
            println!("invalid address '{}'", value);
            process::exit(1);
        }
    }
}

fn parse_disk_set(value: &str) -> u8 {
    match value.parse::<u8>() {
        Ok(number) if number <= 9 => number,
        _ => {
            println!("invalid disk set '{}' (expected 0..9)", value);
            process::exit(1);
        }
    }
}

pub fn usage() {
    println!("{}", USAGE_HEAD);
    for image in IMAGES.iter() {
        if image.id == "iload" {
            println!("    {} (or hexload) for {} using the serial console",
                image.id, image.name);
        } else {
            let filename = Path::new(IMAGES_FOLDER).join(Path::new(image.file));
            println!("    {} for {} using {}", image.id, image.name,
                filename.to_string_lossy());
        }
    }
    println!("{}", USAGE_TAIL);
}

pub fn load_startup(machine: &mut Mbc2Machine, startup: &Startup) -> Option<u16> {
    let pc = match &startup.source {
        BootSource::Image(image) => {
            machine.int_rx = image.int_rx;
            machine.int_sys_tick = image.int_sys_tick;
            if image.id == "iload" {
                load_hex_from_serial(machine)?
            } else {
                load_image(machine, image)?;
                image.address
            }
        }
        BootSource::Binary { path, address } => {
            println!("Loading {}", path.to_string_lossy());
            let data = read_binary(path)?;
            load_bytes(machine, *address, &data);
            *address
        }
        BootSource::Hex { path } => {
            println!("Loading {}", path.to_string_lossy());
            let text = read_text(path)?;
            load_hex_text(machine, &text)?
        }
    };

    machine.int_rx |= startup.int_rx;
    machine.int_sys_tick |= startup.int_sys_tick;

    Some(pc)
}

fn load_image(machine: &mut Mbc2Machine, image: &ImageDefinition) -> Option<()> {
    let filename = Path::new(IMAGES_FOLDER).join(Path::new(image.file));

    println!("Loading {}", filename.to_string_lossy());

    let data = read_binary(&filename)?;
    load_bytes(machine, image.address, &data);
    Some(())
}

fn read_binary(path: &Path) -> Option<Vec<u8>> {
    match fs::read(path) {
        Ok(data) => {
            if data.len() > 0x1_0000 {
                println!("warning: '{}' is larger than 64 KiB, loading the first 64 KiB",
                    path.to_string_lossy());
            }
            Some(data)
        }
        Err(error) => {
            println!("Error opening the file '{}': {}",
                path.to_string_lossy(), error);
            None
        }
    }
}

fn read_text(path: &Path) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) => {
            println!("Error reading the file '{}': {}",
                path.to_string_lossy(), error);
            None
        }
    }
}

fn load_bytes(machine: &mut Mbc2Machine, address: u16, data: &[u8]) {
    let mut target = address;
    for byte in data.iter().take(0x1_0000) {
        machine.poke(target, *byte);
        target = target.wrapping_add(1);
    }
}

struct HexRecord {
    address: u16,
    kind: u8,
    data: Vec<u8>,
}

/// Parse the part of an Intel-HEX line after the leading ':'.
fn parse_hex_record(body: &str) -> Result<HexRecord, String> {
    let chars = body.as_bytes();
    if chars.len() < 10 || chars.len() % 2 != 0 {
        return Err("malformed record".to_string());
    }

    let mut bytes = Vec::with_capacity(chars.len() / 2);
    for pair in chars.chunks(2) {
        match (hex_value(pair[0]), hex_value(pair[1])) {
            (Some(high), Some(low)) => bytes.push((high << 4) | low),
            _ => return Err("non-hex character in record".to_string()),
        }
    }

    let length = bytes[0] as usize;
    if bytes.len() != length + 5 {
        return Err(format!("byte count {} does not match {} data bytes",
            length, bytes.len().saturating_sub(5)));
    }

    let address = ((bytes[1] as u16) << 8) | bytes[2] as u16;
    let kind = bytes[3];
    let checksum = bytes[bytes.len() - 1];
    let sum = bytes[..bytes.len() - 1].iter()
        .fold(0u8, |accumulator, byte| accumulator.wrapping_add(*byte));
    let calculated = (!sum).wrapping_add(1);
    if calculated != checksum {
        return Err(format!("checksum error: calc=0x{:02X}, got=0x{:02X}",
            calculated, checksum));
    }

    Ok(HexRecord {
        address,
        kind,
        data: bytes[4..4 + length].to_vec(),
    })
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn load_hex_text(machine: &mut Mbc2Machine, text: &str) -> Option<u16> {
    let mut start: Option<u16> = None;
    let mut eof = false;

    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let body = match line.strip_prefix(':') {
            Some(body) => body,
            None => continue,
        };
        match parse_hex_record(body) {
            Ok(record) if record.kind == 0x00 => {
                apply_data_record(machine, &record, &mut start);
            }
            Ok(record) if record.kind == 0x01 => {
                eof = true;
                break;
            }
            Ok(record) => {
                println!("Intel-HEX record type 0x{:02X} ignored", record.kind);
            }
            Err(error) => {
                println!("Intel-HEX line {}: {}", index + 1, error);
            }
        }
    }

    if !eof {
        println!("Intel-HEX: warning: no end-of-file record");
    }
    finish_hex(machine, start)
}

/// The IOS hex loader: read Intel-HEX lines from the serial console, load
/// them and boot the lowest loaded address.
fn load_hex_from_serial(machine: &mut Mbc2Machine) -> Option<u16> {
    write_str(machine, "Intel-Hex Loader\r\n");
    write_str(machine, "Waiting HEX input stream...\r\n");

    let mut line: Vec<u8> = Vec::new();
    let mut in_line = false;
    let mut start: Option<u16> = None;

    loop {
        let received = machine.serial_read();
        match received {
            b':' => {
                in_line = true;
                line.clear();
            }
            b'\r' | b'\n' => {
                if in_line && !line.is_empty() {
                    let body = String::from_utf8_lossy(&line).into_owned();
                    // The IOS echoes the line without the leading ':'.
                    write_str(machine, &body);
                    write_str(machine, "\r\n");
                    match parse_hex_record(&body) {
                        Ok(record) if record.kind == 0x00 => {
                            apply_data_record(machine, &record, &mut start);
                        }
                        Ok(record) if record.kind == 0x01 => {
                            return finish_hex(machine, start);
                        }
                        Ok(record) => {
                            write_str(machine, &format!(
                                "Record type: 0x{:02X}\r\n", record.kind));
                        }
                        Err(error) => {
                            write_str(machine, &format!("Intel-HEX error: {}\r\n", error));
                        }
                    }
                }
                in_line = false;
                line.clear();
            }
            byte if in_line => line.push(byte),
            _ => {}
        }
    }
}

fn apply_data_record(machine: &mut Mbc2Machine, record: &HexRecord, start: &mut Option<u16>) {
    *start = Some(match *start {
        Some(address) => address.min(record.address),
        None => record.address,
    });
    for (offset, byte) in record.data.iter().enumerate() {
        machine.poke(record.address.wrapping_add(offset as u16), *byte);
    }
}

fn finish_hex(machine: &mut Mbc2Machine, start: Option<u16>) -> Option<u16> {
    let start = match start {
        Some(start) => start,
        None => {
            println!("Intel-HEX: no data records found");
            return None;
        }
    };

    println!("Start address: 0x{:04X}", start);

    // Like the IOS loader, execution starts at 0.  If the program does not
    // start there, inject a JP to its lowest address.
    if start > 0 {
        machine.poke(0, 0xC3); // JP nn
        machine.poke(1, (start & 0xFF) as u8);
        machine.poke(2, (start >> 8) as u8);
    }

    Some(0)
}

fn write_str(machine: &mut Mbc2Machine, text: &str) {
    for byte in text.bytes() {
        machine.serial_write(byte);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_data_record() {
        let record = parse_hex_record("020100003E07B8").unwrap();
        assert_eq!(record.address, 0x0100);
        assert_eq!(record.kind, 0x00);
        assert_eq!(record.data, vec![0x3E, 0x07]);
    }

    #[test]
    fn parses_an_end_of_file_record() {
        let record = parse_hex_record("00000001FF").unwrap();
        assert_eq!(record.address, 0);
        assert_eq!(record.kind, 0x01);
        assert!(record.data.is_empty());
    }

    #[test]
    fn rejects_a_bad_checksum() {
        assert!(parse_hex_record("020100003E07B9").is_err());
    }

    #[test]
    fn rejects_a_bad_length() {
        assert!(parse_hex_record("030100003E07B7").is_err());
    }
}
