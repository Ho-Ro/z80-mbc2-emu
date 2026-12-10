# Local fork of iz80 0.5.1

This directory is a copy of the `iz80` crate version 0.5.1
(https://github.com/ivanizag/iz80, BSD-3-Clause, see `LICENSE`).

It is vendored only to add what the Z80-MBC2 emulator needs:

- `Machine::interrupt_ack()`: lets the emulated device supply the byte for
  the interrupt acknowledge cycle (the RST opcode for IM 0, the vector low
  byte for IM 2) and drop its interrupt request at the same moment, as the
  real IOS does with `INT_`. The default `0xFF` is `RST 38h`.
- Interrupt mode 0 support (executes the supplied `RST nn`).
- Interrupt mode 2 support (reads the service address from `256 * I + vector`).

Upstream 0.5.1 differs from 0.4.0 in ways that matter here, so the fork was
rebased onto it rather than staying on 0.4.0:

- `IRQ_ADDRESS` is `0x0038` (fixed upstream in 0.4.4, issue #9).
- `Machine::peek` and `Machine` methods take `&mut self`; `Mbc2Machine` was
  updated to match.
- `Cpu::registers()` takes `&mut self`.
- `Cpu` is `Send + Sync`; `get_interrupt_mode()` is exposed.

Nothing else was changed. Keep this in sync with upstream if the emulator is
ever moved to a newer `iz80` release that supports IM 0/2.
