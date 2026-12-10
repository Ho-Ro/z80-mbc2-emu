# z80-mbc2-emu -- Z80-MBC2 emulator

## What is this?

This is an emulator to run the ROM and disk images prepared for the Just4Fun's Z80-MBC2.
The Z80-MBC2 is an easy to build Z80 single board computer with just 4 ICs.
See [Z80-MBC2: a 4 ICs homebrew Z80 computer](https://hackaday.io/project/159973-z80-mbc2-a-4-ics-homebrew-z80-computer).
This emulator can be used to test the SD content on a Linux, MacOS or Windows computer.

## What it does?

The emulator is based on the [latest version of the Z80-MBC2 firmware](https://github.com/Ho-Ro/Z80-MBC2/tree/main/IOS-Z80-MBC2-NG).
It can run Forth, CP/M 2.2, QP/M 2.71, CP/M 3.0, UCSD Pascal, Collapse OS and Fuzix.
A raw binary or an Intel-HEX file can also be loaded directly from the command line,
with optional serial-receive and system-tick interrupts. Interrupt modes 0, 1 and 2 are supported.

## Installation
Extract the [latest zip](https://github.com/Ho-Ro/z80-mbc2-emu/releases) for Linux, MacOS or Windows.

The Z80-MBC2 SD contents must be extraced to a directory named `sd`.
You can run `download.sh` or `download.bat` to automatically download and extract the files from  https://cdn.hackaday.io/files/1599736844284832/SD-S220718-R290823-v2.zip .
You can update with the (zipped) CP/M3 images from https://github.com/Ho-Ro/Z80-MBC2:

- [A:](https://github.com/Ho-Ro/Z80-MBC2/raw/refs/heads/main/SD/DS2N00.DSK.CPM3.zip) (stable CPM3 system)
- [A:](https://github.com/Ho-Ro/Z80-MBC2/raw/refs/heads/main/SD/DS2N00.DSK.ZPM3.zip) (experimental ZPM3 system)
- [N:](https://github.com/Ho-Ro/Z80-MBC2/raw/refs/heads/main/SD/DS2N13.DSK.zip) (BIOS development disk)

## Usage
To list the boot options available, execute `z80-mbc2-emu` without parameters:
```
$ ./z80-mbc2-emu --help
z80-mbc2-emu https://github.com/Ho-Ro/z80-mbc2-emu
Emulation of the Z80-MBC2-NG, https://github.com/Ho-Ro/Z80-MBC2

Press ^_^_ (double CTRL UNDERLINE) to return to host

Usage: z80-mbc2-emu [OPTIONS] [IMAGE]

  IMAGE can be:

    iload (or hexload) for iLoad (built-in Intel-Hex loader) using the serial console
    basic for Basic using sd/basic47.bin
    forth for Forth using sd/forth13.bin
    autoboot for Autoboot using sd/autoboot.bin
    cpm22 for CP/M 2.2 using sd/cpm22.bin
    qpm for QP/M 2.71 using sd/QPMLDR.BIN
    cpm3 for CP/M 3.0 using sd/CPMLDR.COM
    pascal for UCSD Pascal using sd/ucsdldr.bin
    collapse for Collapse OS using sd/cos.bin
    fuzix for Fuzix OS using sd/fuzix.bin

  or load a program directly:
    --bin FILE       load a raw binary (or an Intel-HEX file if it ends in .hex)
    --hex FILE       load an Intel-HEX file
    --addr ADDRESS   load address for --bin (hex or decimal, default 0x0000)
    --int_rx         enable the serial receive interrupt at startup
    --int_sys_tick   enable the system tick interrupt at startup
    --disk-set N     SD disk set for a directly loaded program (default 0)

Interrupts are off by default when a program is loaded with --bin or --hex.

Download the images from https://cdn.hackaday.io/files/1599736844284832/SD-S220718-R290823-v2.zip into the 'sd' directory.
```

To boot any of the available environments, execute `z80-mbc2-emu` with the code of the environment. For example:
```
$ ./z80-mbc2-emu cpm22
z80-mbc2-emu https://github.com/Ho-Ro/z80-mbc2-emu
Emulation of the Z80-MBC2-NG, https://github.com/Ho-Ro/Z80-MBC2

Press ^_^_ (double CTRL UNDERLINE) to return to host

Loading sd/cpm22.bin


Z80-MBC2 CP/M 2.2 BIOS - S030818-R120923
CP/M 2.2 Copyright 1979 (c) by Digital Research

A>DIR
A: ASCIART  BAS : ASM      COM : AUTOEXEC SUB : AUTOEXEC TXT
A: D        COM : DDT      COM : DUMP     COM : ED       COM
A: GENHEX   COM : GPELED   BAS : GPIO     BAS : HELLO    ASM
A: HELLO    COM : LOAD     COM : MAC      COM : MBASIC   COM
A: MBASIC85 COM : PEG      COM : PIP      COM : RTC      BAS
A: STARTREK BAS : STAT     COM : SUBMIT   COM : TREKINST BAS
A: USERLED  BAS : XMODEM   CFG : XMODEM   COM : XSUB     COM
A: ZDE16    COM : ZDENST16 COM
A>
```

A binary or hex (for example one of the BASIC interrupt-mode tests from [Z80-MBC2](https://github.com/Ho-Ro/Z80-MBC2)) can be loaded directly.
Interrupt settings are off by default and can be enabled per source, e.g. for Basic using IM2:
```
$ ./z80-mbc2-emu --hex BASIC/basic47_im2.hex --int_rx --int_sys_tick
```

The `iload` option implements the IOS Intel-HEX loader itself, so it does not
need `sd/iload.bin`. Paste or pipe Intel-HEX lines to the serial console; the
emulator loads them and starts at the lowest loaded address, like the IOS.

## How does it work?

The Z80-MBC2 has a clever design based on a Z80 and a memory IC, both controlled by an Atmega microcontroller.
The Atmega is able to put bytes on the data bus and can inject content to the RAM by generating code on the fly.
It can also respond to IN and OUT ports with 1 bit adressing.
It uses that as the interface with the Z80 programs.
Via this interface it provides services related with the serial ports, the SD card storage,
the real time clock, the user led and button, and the GPIO.

This emulator emulates the Z80 and provides the same services given by the Atmega
using the same IN and OUT ports. Instead of the serial port, it uses the terminal.
Instead of the SD, it uses a directory named `sd` with the same contents.

## TODO

- User led changes are shown as an in-place `*` (on) / `o` (off) indicator,
followed by a backspace so the console does not scroll
- The USER button and the GPIO are not connected to anything
- Save the printer output to a file
