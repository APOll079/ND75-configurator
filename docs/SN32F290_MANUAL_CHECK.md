# SN32F290 User's Manual cross-check of the firmware notes

Source: SONiX "SN32F290 Series" User's Manual, version 1.8, 273 pages (cover title "SN32F299"). Page numbers below are the printed page numbers, which equal the PDF page index.
Firmware: V1.03 image (`img.bin`), emulated with the harness in the session scratchpad (`fmtools/emu.py`, `ann.txt`).
Read-only analysis. Nothing was sent to hardware. Confidence tags: H = read directly from manual and code, M = one inference step, L = guess.

## 0. Identification and ground rules

* The manual covers SN32F299F (LQFP80), SN32F298F (LQFP64) and SN32F297F (LQFP48) (p.16, p.20-22). The memory map (p.39) matches every peripheral base our notes use, so the register chapters apply directly.
* The firmware arms P0.18, P0.19, P1.19 and P3.19 as wake pins (section 1.4). Those pins appear only in the LQFP80 pinout (p.20, pins 41-43 for P0.18/P0.19/P3.19; P1.19 is the `ALE/P1.19` pin) and not in the 64- and 48-pin pinouts (p.21-22). So the keyboard MCU is very likely the **SN32F299F (LQFP80)**. M-H. A chip marking or the updater's device ID would settle it. The manual's own starter kit uses an SN32F299F (p.262).
* Manual port naming is P0..P3 only (GPIO0..GPIO3, p.81). Our notes call the block at `0x4004A000` "P4". It is **GPIO3 = P3** (p.81). Same hardware, wrong label. Cosmetic, but it matters when mapping pins: the dead nRF code "SCK = P4.5, MOSI = P4.6" is P3.5/P3.6, which are the **SWDIO/SWCLK** pins by default (p.66, p.258), another hint that the code is dead.
* Peripheral-clock gate map: SYS1_AHBCLKEN bit 5 = CT16B0, 6 = CT16B1, 7 = CT16B2, 8 = CT16B3, 9 = CT16B4, 10 = CT16B5, 18 = UART2 (p.69-70). The chip has no 32-bit timers. "CT32" in our notes does not exist (the manual's own PRST table has a typo "CT32B0" for bit 8, p.73).

## 1. Register-by-register verdicts

Verdict key: CONFIRMED, WRONG (correction given), NOT COVERED (manual does not say).

### 1.1 System control, clock, power

| Address | Our note | Manual name and bits | Verdict |
|---|---|---|---|
| `0x40060000` | oscillator/clock block | SYS0_ANBCTRL: bit0 IHRCEN, bit2 ELSEN, bit4 EHSEN, bit5 EHSFREQ (p.62) | CONFIRMED as clock block. Sleep entry `0x1096` ANDs it with `0x0FFFFFEE`, clearing IHRCEN and EHSEN. |
| `0x40060004` | "oscillator/PLL enable", value `0x8002` | SYS0_PLLCTRL: bit15 PLLEN, bit12 PLLCLKSEL (0 = IHRC), bit5 PSEL (0 = P=2), bits2:0 MSEL (010 = M=8) (p.62-63). `0x8002` = PLL on, source IHRC 12 MHz, M=8, P=2: 12 x 8 / 2 = **48 MHz**. The manual's recommended table lists exactly this row (p.63). | CONFIRMED (H). The "48 MHz is not read from a register" open item is closed by the register value plus the PLLRDY wait. |
| `0x40060008` | "ready bit" | SYS0_CSST: bit6 PLLRDY, bit4 EHSRDY, bit2 ELSRDY, bit0 IHRCRDY (p.63). `0x14052` polls bit 6. | CONFIRMED |
| `0x4006000C` | "CLKSEL = 4", read-back wait | SYS0_CLKCFG: SYSCLKSEL[2:0] (bits 2:0) 000 IHRC, 001 ILRC, 010 EHS, 011 ELS, 100 PLL; SYSCLKST[2:0] (bits 6:4) read-only status (p.63-64). | CONFIRMED. `0x13FA8` maps status 0..4 to 12 MHz / 32 kHz / 16 MHz / 32768 / 48 MHz, which agrees with the encoding. The firmware's "16 MHz" for EHS is its own constant. |
| `0x40060010` | AHB divider | SYS0_AHBCP: bit3 DIV1P5 (SYSCLK/1.5), bits2:0 AHBPRE (/1 /2 /4 ... /128) (p.64). Firmware writes 0, then clears bit 3. | CONFIRMED |
| `0x40060024` | "str r1,[0x40060024] then bx 0x1FFF0301" (ROM entry) | SYS0_IVTM, interrupt-vector-table mapping. Writes are **ignored** unless bits 31:16 = 0xA5A5 (p.66). In emulation of `0x18A6` the value stored is `0x4004A000` (a leftover register, the GPIO3 base), so the write is a no-op. | The jump itself is CONFIRMED (Boot ROM = `0x1FFF0000-0x1FFF0FFF`, p.39, p.252). The `str` is NOT a remap; it is ignored (M-H: r1 comes from `0x39B0`'s last use). |
| `0x40060028`, `0x4006002C` | `0x4006002C` read in IRQ0 as "wake pin" | SYS0_NDTCTRL (+0x28, bit1 NDT5V_IE) and SYS0_NDTSTS (+0x2C, bit1 NDT5V_DET, **cleared by writing 1**) (p.67). IRQ0 = NDT (noise detect), not a wake pin (p.43). `0x954` writes `[0x40060028] = 2` and enables IRQ0, so the 5 V-domain noise detector is armed at boot. | **WRONG** label. IRQ0 ISR `0x962` and the `[0x20000026]`/`[0x20000028]` 0x5A-tick debounce in the SysTick handler are a **power-noise (EFT) filter**, not a USB-wake debounce. `0x10C2` refuses to enter sleep while `[0x20000026] == 1`. The ISR clears NDTSTS by writing 0; the manual says write 1 clears it, so the flag may never clear (M, hardware test needed). |
| `0x40062000` | "unlocks with `0x5AFA0039`", flash wait states `0x5AFA0000/..29/..39` | FMC FLASH_LPCTRL: bits 31:16 FMCKEY must be 0x5AFA, LPMODE[5:0]: `000000` HCLK<=24 MHz, `101001` (0x29) 24 < HCLK <= 48 MHz, `111001` (0x39) HCLK > 48 MHz, others reserved and "may force a hard fault" (p.255). | Partly WRONG. It is a flash power/wait-state register, not an "unlock". `0x13FA8` picks 0x29 at 48 MHz, which is exactly the manual's value (CONFIRMED). ClockInit's `0x39` before the switch is the conservative "above 48 MHz" setting (harmless). Reset writes `0x5AFA0031` (`0x13F44`): 0x31 = `110001` is **not in the manual's table** (reserved). Unexplained (M); it boots, so silicon accepts it. |
| `0x40062004/08/0C/10` | status, control, data, address | FLASH_STATUS bit0 BUSY, bit2 ERR; FLASH_CTRL bit0 PG, bit1 PER, bit2 MER, bit6 START; FLASH_DATA; FLASH_ADDR (multiples of 8) (p.255-256). Erase `0x137E0` = CTRL 2 (PER), ADDR, START (0x40), wait BUSY. Program `0x13814/0x138A4/0x138FA` = CTRL 1 (PG), ADDR, DATA, START every second word (8-byte unit), poll BUSY and ERR. | CONFIRMED (H). The "START after every pair of words" matches the p.254 rule "fill >= 8 bytes". Page size 1024 B confirmed (p.251-252), so notes "1 KB pages" CONFIRMED. The WDT feed before erase matches the p.251 rule. |
| `0x4005E000` | clock enables, bits 5-8 and 10 gate five timers, bit 18 UART | SYS1_AHBCLKEN (p.69-70): bits 5-10 CT16B0-5, bit 18 UART2, bit 24 WDT (reset value 1), bit 26 LCD, bit 4 USB | CONFIRMED. Reset code writes `0x05000000` then `0x01000000`: it briefly enables the LCD block (bit 26), writes LCD_CTRL, and gates it again. |
| `0x40034000` | "clock/peripheral enable" (`0x13F44`) | LCD_CTRL (p.210-211): `[0x40034000] = 2` sets VLCD[3:0] = 0001 (VLCD = 0.97 VCC) with LCDENB = 0. | **WRONG** label (it is the LCD block, not a clock enable). Effect is harmless boilerplate (M). |
| `0x40032040` | "probably the PMU sleep request (L)" | PMU_CTRL, offset 0x40 from `0x40032000`: MODE[2:0] 010 = WFI enters **Deep-sleep**, 100 = WFI enters **Sleep**, 000 disable (p.79; procedure p.75). | CONFIRMED, upgrade L to H. Note the firmware uses **both** modes: `0x10C2` (USB suspend path) writes 4 (Sleep), the radio-mode path at `0x234..0x29E` writes 2 (Deep-sleep). |
| `0x40010000` | watchdog, feed `0x5AFA55AA` at +0xC | WDT_CFG (+0, bit0 WDTEN, bit1 WDTIE, bit2 WDTINT, key 0x5AFA in 31:16), WDT_TC (+8, reload = TC+1), WDT_FEED (+0xC, key 0x5AFA + 0x55AA) (p.152-153) | CONFIRMED. `0x8E54` writes TC = 0x3E (63 counts) and WDTEN with WDTIE = 0, i.e. **reset mode** (the interrupt ISR `0x8E18` is not used). Timeout = 63 x 128 / f(WDT_PCLK = ILRC / WDTPRE, default /1) = 8064 / 32768 = **about 246 ms** (252 ms if ILRC = 32.000 kHz) (p.150, clock diagram p.19). The sleep entry clears WDTEN at `0x254` and `0x8E54` re-arms it after wake. |
| `0x4006xxxx` vs `0xE000ED0C` | n/a | SYSRESETREQ in AIRC with key 0x05FA (p.46) | NOT USED by firmware as far as traced. |

### 1.2 Interrupt vectors and NVIC

| Notes | Manual (p.43-44) | Verdict |
|---|---|---|
| IRQ0 `0x962` "wake pin ISR" | IRQ0 = NDT (noise detect) | **WRONG** (see above) |
| IRQ1 `0xF06` USB | IRQ1 = USB | CONFIRMED |
| IRQ6 `0x13A44` "UART RX/TX ISR, radio UART `0x4001C000`" | IRQ6 = **SPI0**; `0x4001C000` = SPI0 (p.162). The ISR tests SPI0_RIS (+0x14) bit 5 = DMATCIF (DMA transfer complete), clears it with SPI0_IC (+0x18) bit 5, then raises two chip-select GPIOs (P0.13 and P1.8) and disables IRQ6 (p.164-165). | **WRONG**. It is the panel SPI0-DMA completion ISR (FIRMWARE_MAP_2 already says "panel SPI-DMA"; only FIRMWARE_MAP.md row 22 and section 14's "UartIsr" label need fixing). |
| IRQ8 `0x13ACC` UART | IRQ8 = UART2 | CONFIRMED (UART at `0x40054000` = UART2, p.182) |
| IRQ19 `0x611C` scan timer | IRQ19 = CT16B3 (`0x40006000`) | CONFIRMED |
| IRQ25 `0x8E18` WDT | IRQ25 = WDT | CONFIRMED (but disabled: `0x8E72` writes ICER bit 25; WDT runs in reset mode) |
| IRQ28, 30, 31 GPIO | IRQ28 = P3, IRQ29 = P2, IRQ30 = P1, IRQ31 = P0 | CONFIRMED (the three armed ports are P3, P1, P0, so port "P4" = P3) |
| NVIC `0xE000E100/E180/E280` | ISER / ICER / ICPR (p.44-45) | CONFIRMED |
| SysTick `0xE000E010/14/18` | CTRL/LOAD/VAL (p.41-42) | see 1.6 |

### 1.3 GPIO

| Address | Verdict |
|---|---|
| `0x40044000` P0, `0x40046000` P1, `0x40048000` P2, `0x4004A000` P3 | CONFIRMED bases (p.81). `0x4004A000` is P3, not "P4". |
| +0x00 DATA, +0x04 MODE (1 = output), +0x08 CFG (reset `0xAAAAAAAA`: no pull, Schmitt on), +0x0C IS, +0x10 IBS, +0x14 IEV, +0x18 IE, +0x1C RIS, +0x20 IC, **+0x24 BSET, +0x28 BCLR** | CONFIRMED (p.81-85). Notes' "+0x24/+0x28 set/clear" is right. |
| Wake arming `0xDBA` | Decoded with the manual: MODE bit cleared (input), IS = 0 (edge), IEV = 0 (rising), IBS selects both edges, IC cleared, IE set. **P0** (IRQ31): IBS bit 10 = both edges on P0.10; rising on P0.18, P0.19. **P1** (IRQ30): both edges on P1.1, P1.2; rising on P1.14, P1.15, P1.19. **P3** (IRQ28): rising on P3.19. Notes' pin masks `0xC0400`, `0x8C006`, bit 19 CONFIRMED. |
| Row drive `0x60C0` / `0x5E08` | `0x60C0` writes BCLR on P0 (bits 8,9,11), P1 (4,5), P2 (10-13), P3 (8-13,16-18): these are the anode/row-group lines; `0x5E08` writes **BSET** on one of them when any LED in the slice has a non-zero value. See 2.3 for the polarity consequence. |

### 1.4 Pin routing (PFPA, `0x40042000`) - NOT a timer

`0xA58` is the only writer of `0x40042000`. Our notes call it "timer E (period `0xF5BF`, probably ADC/USB time base)". **WRONG.** `0x40042000` is the **PFPA (peripheral function pin assignment)** block (p.86-94); the values are pin-mux selects:

| Offset | Register | Value written | Decode (p.88-94) |
|---|---|---|---|
| +0x00 | PFPA_CT16B0 | `0x3302` | PWM0 = P2.6, PWM1 = P2.9, PWM2 = P2.8, PWM3 = P2.14 (PWMnN pins left at default) |
| +0x04 | PFPA_CT16B1 | `0x700` | bits 8, 9, 10 set: PWM8 = P2.0, PWM9 = P2.4, PWM10 = P2.7; PWM4..7 = P0.4..P0.7 (default) |
| +0x08 | PFPA_UART | `0xF00` | URXD2 = P1.6, UTXD2 = P1.7 (both value 11) |
| +0x0C | PFPA_I2C | 0 | I2C pins unused (firmware I2C is bit-banged) |
| +0x10 | PFPA_SPI | `0xF5BF` | SPI1: SEL1 = P0.13, SCK1 = P0.12, MOSI1 = P1.11, MISO1 = P1.10. SPI0: SEL0 = P1.8, SCK0 = P3.0, MOSI0 = P3.2, MISO0 = P3.1 |
| +0x14 | PFPA_I2S | 0 | unused |
| +0x18 | PFPA_CT16B2 | 1 | PWM0 = P2.5, PWM1 = P2.1, PWM2 = P2.2, PWM3 = P2.3 |
| +0x1C, +0x20 | CT16B3, CT16B4 | 0 | unused |
| +0x24 | PFPA_CT16B5 | `0xAA` | PWM0 = P1.1, PWM1 = P1.2, PWM2 = P1.0, PWM3 = P1.18 |

All values M-H (table-decoded). Consequences: the radio-module UART is on P1.6/P1.7; the external flash is on SPI1 and the screen on SPI0 (both on the manual's 3.3 V VDDIO1 pin group, p.263, which is a nice consistency check); the PWM column pins are P2.6/P2.9/P2.8/P2.14 (CT16B0), P0.4-P0.7 and P2.0/P2.4/P2.7 (CT16B1), P2.5/P2.1/P2.2/P2.3 (CT16B2). Two further channels (CT16B5 PWM2/PWM3 = P1.0, P1.18) are enabled but always loaded with 0 (see 2.1).

### 1.5 Timers (CT16Bn) - see section 2 for values

| Address | Notes | Manual | Verdict |
|---|---|---|---|
| `0x40000000`, `0x40002000`, `0x40004000`, `0x40006000`, `0x4000A000` | five timers | CT16B0, B1, B2, B3, B5 (B4 at `0x40008000` unused) (p.123) | CONFIRMED |
| `+0x80` "block" offsets (`0x40000080`...) | "PWM block" | The firmware uses `base+0x80` as a pointer so that `[ptr+0x18]` = `base+0x98` = **CT16Bn_PWMCTRL**; `[ptr+0x20]` of B1 = `0x400020A0` = **CT16B1_PWMENB**; `[ptr+0x24]` of B1 = `0x400020A4` = **CT16B1_PWMIOENB**; `[ptr+0x28]`/`[ptr+0x2C]` of B3 = `0x400060A8` **RIS** / `0x400060AC` **IC** (p.132-147). | CONFIRMED (the notes' "+0x28/+0x2C match flag read/clear" = RIS/IC). |
| `+0x08` write `0x17` | "timer config" | CT16Bn_PRE (p.125) = 23 | CONFIRMED value, now decoded |
| `+0x20` of B3 = `0x5A0000FF` | scan period, U | CT16B3_MR0 (key 0x5A in 31:24 required for B0/2/3/4/5, p.131) = 255 | decoded (2.1) |
| `+0x14` of B3 = `0x5A000003` | n/a | CT16B3_MCTRL: bit0 MR0IE, bit1 MR0RST (p.127) | decoded |
| `+0x00` = 2 then wait, then `|= 1` | n/a | TMRCTRL: bit1 CRST (self-clearing), bit0 CEN (p.124, "CEN shall be set at last") | CONFIRMED |
| `0x40042000` "timer E" | U | PFPA (1.4) | **WRONG** |
| Reset-time `5A000000` writes to match registers (`0x1364C`) | zeroing | Match registers with PWMKEY 0x5A and value 0 | CONFIRMED |

### 1.6 SysTick

`0x6F58`: `LOAD = 23999`, `VAL = 0xFF` (any write clears), `CTRL = 7`. Manual p.40-42: 24-bit down counter; **CLKSOURCE is fixed to the system clock** (bit 2 reads 1); TICKINT bit 1; ENABLE bit 0. Tick = 24000 cycles = **0.5 ms at 48 MHz**, exactly as noted. CONFIRMED (H). Extra manual facts: the manual calls the timer "10 ms" but that is only the example; "SysTick stops if the clock stops in low power mode" (p.41), which is why the firmware writes CTRL = 0 and re-inits at wake. SYSTICK_CALIB reads `TENMS = 0xA71FF` (p.42), unrelated to 48 MHz. The LED random generator reading `VAL` gets values 0..23999 (the reload range), consistent with the harness.

### 1.7 UART (`0x40054000` = UART2)

Registers (p.182-188): +0x00 RB/TH/DLL, +0x04 IE/DLM, +0x08 II/FIFOCTRL, +0x0C LC, +0x14 LS, +0x1C SP, +0x20 ABCTRL, +0x28 FD, +0x30 CTRL, +0x34 HDEN.

| Firmware (`0x13B7E`) | Meaning | Verdict |
|---|---|---|
| AHBCLKEN bit 18 | UART2CLKEN | CONFIRMED |
| LC = `0x83` | DLAB = 1, WLS = 11 (8 bits), no parity, 1 stop | CONFIRMED 8N1 |
| FD = 0 | OVER8 = 0 (16x oversampling), DIVADDVAL = 0, so the fractional divider is disabled | CONFIRMED |
| DLL = `0x1A`, DLM = 0 | divisor 26 | CONFIRMED, baud in 2.4 |
| LC &= ~0x80 | DLAB off | |
| FIFOCTRL (`+0x08`) = 7 | FIFOEN = 1, bits 2:1 "reserved" (16550 FIFO resets), RXTL = 00 (1 character trigger) | CONFIRMED |
| IE (`+0x04`) = `0x317` (`0x13B76`) | ABTOIE (9), ABEOIE (8), TEMTIE (4), RLSIE (2), THREIE (1), RDAIE (0) | CONFIRMED. The notes only mention RLS; **auto-baud interrupts are also enabled**. |
| CTRL (`+0x30`) = `0xC1` | TXEN, RXEN, MODE = 000 (UART), UARTEN | CONFIRMED |
| ISR `0x13ACC` reads II (+0x08), extracts INTID bits 3:1 (1 THRE, 2 RDA, 3 RLS, 7 TEMT) | p.184 table | CONFIRMED. On ABEOIF/ABTOIF (II bits 8/9) it writes ABCTRL bits 8/9 (clear flags, p.187). |
| Orphan code `0x13BF0` writes `0x307` to ABCTRL (`+0x20`) = START + MODE + AUTORESTART | auto-baud start | NEW. No caller or pointer found in the image (H), so auto-baud is never started; the divisor stays 26. If a build ever called it, the UART would re-measure the baud from the next start bit. |
| Orphans `0x13BFA`, `0x13C12` | UARTEN set + clock gate on/off | no caller; the UART clock is never gated (matches the notes) |
| TX poll `0x13BDE` | tests LS bit 5/6 | LS bit5 THRE, bit6 TEMT (p.185-186). CONFIRMED |

UART_PCLK: the manual has no UART prescaler in SYS1_APBCP0/1 (p.70-71) and the clock diagram (p.19) feeds UARTn_PCLK from HCLK, so **UART_PCLK = HCLK** (M-H; the text of chapter 15 never states it explicitly, so NOT COVERED in words).

### 1.8 USB (`0x4005C000`)

USB register map, p.241: INTEN +0x00, INSTS +0x04, INSTSC +0x08, ADDR +0x0C, CFG +0x10, SGCTL +0x14, EP0CTL +0x18, EP1..6CTL +0x1C..0x30, EPTOGGLE +0x3C, EP1..6BUFOS +0x48..0x5C, FRMNO +0x60, PHYPRM +0x64, RWADDR +0x78, RWDATA +0x7C, RWSTATUS +0x80, SRAM +0x100 (512 B).

| Firmware | Manual | Verdict |
|---|---|---|
| ISR reads `0x4005C004` | USB_INSTS | CONFIRMED |
| ISR writes `0xFEFBFFFF` to `+0x08` | USB_INSTSC (write-1-clear; leaves bit 24 EP0_PRESETUP and bit 18 ERR_SETUP uncleared, which the manual says do not raise interrupts, p.243) | CONFIRMED |
| bit 25 test then `0xEEC` | BUS_WAKEUP (p.242) | CONFIRMED (clock restore on bus wake) |
| bit 31 then `0xEEC`, `0x12FC` | BUS_RESET | CONFIRMED |
| bit 30 then `0x1326` sets `0x200012E8` bit 1 | BUS_SUSPEND (p.242) | CONFIRMED. The notes' "third status bit, very likely suspend" is now certain: it is bit 30 BUS_SUSPEND. |
| bit 29 then `0xEEC`, `0x1332` | BUS_RESUME | CONFIRMED |
| bit 23 then `0x181E` | EP0_SETUP | CONFIRMED |
| bit 22 then `0x18A6` | **EP0_IN** (IN ACK complete) | CONFIRMED the corrected view in FIRMWARE_MAP_2 (0x18A6 runs at the status/IN stage and holds the bootloader magic compare; the bytes were captured earlier). FIRMWARE_MAP.md row 17 still says "0x18A6 = EP0 OUT"; fix it. |
| bit 21 then `0x194C` | **EP0_OUT** (OUT ACK, the data stage) | CONFIRMED (`0x194C` = UsbEp0OutData in MAP_2) |
| `0x4005C048` in `0x0C4C` "UsbEpConfig(ep, size)" | USB_EP1BUFOS: `0x0C4C(ep, v)` writes `USB_EPnBUFOS` (n = 1..6, p.248): **buffer offset**, not size | **WRONG** meaning (offset in the 512-byte USB SRAM, word-aligned) |
| Stubs `0xE40..0xE94` "set `0x4005C048`" | They write one bit to `USB_INSTSC` (`0x4005C008`): clear EPn NAK/ACK flags (e.g. `0xE40` bit 5 = EP6_NAK clear, `0xE94` bit 11 = EP4_ACK clear) | **WRONG** (they are event-flag clears) |
| `0x0ECA` "UsbEpArm" writes `0xE0000000` to `EPnCTL` | ENDP_EN = 1, ENDP_STATE = 11 = **STALL** (p.246-247) | The register is EPnCTL (CONFIRMED); the name "arm" is misleading, the value is enable + STALL handshake (M-H; check its callers before renaming). |
| `0x125C` loop of 64 words | USB_RWADDR (`+0x78`), RWDATA (`+0x7C`), RWSTATUS (`+0x80`) bit 0 W_STATUS (self-clears) (p.249-250): a word write into the USB SRAM through the FIFO window | CONFIRMED ("clears 256 B of USB SRAM"). For an emulator: W_STATUS must read back 0. |
| Sleep path ANDs `USB_CFG (+0x10)` with `~0x48000000`; wake side writes INTEN `0xB0000040` (`0x1096`) | USB_CFG bit30 PHY_EN, bit27 ESD_EN cleared (DPPU_EN bit 29 stays set); INTEN bits 31 BUS_IE, 29 USB_IE, 28 BUSWK_IE, 6 EPN_ACK_EN (p.241, 245) | CONFIRMED, new detail: D+ pull-up stays on while the PHY is off. The manual says the PHY is disabled automatically in sleep and deep-sleep anyway (p.245). |

Bootloader: the manual documents only a **UART0** ISP boot loader in the 4 KB Boot ROM (p.252, 21.7), entered when BOOT pin **P1.3** is low at reset or by the BLEN code option (p.47, p.258). A **USB** boot loader (VID/PID 0C45:7140 in our notes) and the `AA 42 89 5A ...` magic are NOT COVERED by the manual. The jump target `0x1FFF0301` lies inside the documented Boot ROM (p.39, p.252). The dead nRF code reads address pairs at `0x1FFF0C00` (Boot ROM page 3, p.252): contents NOT COVERED (the manual's UID is at `0x1FFF2450/2458`, p.47).

### 1.9 SPI, I2C, RTC, others

* SPI0 `0x4001C000` and SPI1 `0x40058000`: bases CONFIRMED (p.162). `Spi1Xfer` at `0x6D1C` = one byte on SPI1 (FIFO/STAT registers p.163); SPI0 has DMA with DMATCIF (used by IRQ6, above).
* I2C: the firmware's I2C is **bit-banged** on GPIO (notes). The on-chip I2C0/I2C1 (`0x40018000`, `0x4005A000`) are not used (clock bits 20/21 never set, PFPA_I2C = 0). NOT COVERED by the manual for the bit-banged slave addresses (gauge `0xC6/0xC7`; "RTC at 0xA2/0xA3" is an **external** I2C RTC, not the chip's RTC at `0x40014000`, which is unused as far as traced).
* LCD, EBI, ADC, CMP, OPA, CRC, I2S: not used by the firmware as far as traced.

## 2. Answers to the open questions

### 2.1 What the timer registers mean for the values the firmware writes

Init `0x1368E` (called at boot and after every wake), disassembled and checked in the emulator:

| Timer | Registers written | Meaning (manual page) |
|---|---|---|
| all five (B0, B1, B2, B3, B5) | PRE = 23 | Prescale: TC increments every PR + 1 = 24 PCLK (p.125). PCLK = HCLK (CLKSEL = 0, TMRCTRL never sets it, p.124) = 48 MHz, so **1 TC tick = 24 / 48 MHz = 0.5 us**. |
| B3 (`0x40006000`) | MR0 = 255, MCTRL = MR0IE | MR0RST (reset on match) | Up-counting, TC runs 0..255 and resets on match: **period = MR0 + 1 = 256 ticks = 128 us** (p.116 figure: the match value is held for one tick, then TC resets). IRQ19 fires on each match; RIS bit 0 (`+0xA8`) is read and IC bit 0 (`+0xAC`) written in the ISR. |
| B0 (`0x40000000`) | PWMCTRL = `0x5A00000F` (PWM0-3 enabled, mode 1), IOEN bits 23:20 set by `0x13614` | 4 PWM outputs in **PWM mode 1** (p.139: "PWMn is 0 when TC < MRn", then 1). |
| B2 (`0x40004000`) | same as B0 | 4 outputs, mode 1 |
| B1 (`0x40002000`) | PWMCTRL = `0x5A000000` (all PWMnMODE = 00 = mode 1), PWMENB (`+0xA0`) = `0x7F0`, PWMIOENB (`+0xA4`) = `0x7F0` | **7 outputs PWM4..PWM10** enabled (bits 4-10) (p.140-143). |
| B5 (`0x4000A000`) | PWMCTRL = `0x5A00000C` | PWM2, PWM3 enabled, IOEN set later; their match values are only ever zeroed (`0x1364C`), so they sit at constant "high" while enabled. |
| B0/B1/B2/B5 | no MCTRL, no cycle-length register (MR9 / MR12) | The PWM timers are **free-running**: nobody resets them. The "PWM period" is imposed by B3's interrupt: the ISR stops every timer, zeroes TC, restarts them. The effective PWM period is therefore the slice (below). |

Interrupt timing detail: B3 is stopped at the start of the ISR (`TMRCTRL = 0`) and restarted at its end (`0x61C6`), so **slice time = 128 us (timer) + ISR time**. I measured the ISR in the emulator with an M0 cycle model (ALU 1, load/store 2, taken branch 3, `bl` 4): 835 cycles (17.4 us) for a slice without key scan and 1321 cycles (27.5 us) for slices that also read a key column (`0x388E`, with the `0x7FD6(8)` settle delay), at 48 MHz, **excluding** flash wait states and the 16-cycle exception entry/exit. So:

| Quantity | Value | Confidence |
|---|---|---|
| Tick | 0.5 us | H |
| Ideal slice | 128 us | H |
| Real slice | about 146 us (no key scan) to 156 us (key scan), up to about 10% more with flash wait states | M (cycle model, no hardware) |
| Slices per full frame | 21 (3 colours x 7 row groups; `[0x2000017D]` wraps at 0x15) | H (already in notes) |
| Full-matrix refresh | ideal 21 x 128 us = 2.69 ms = **372 Hz**; real about 3.0-3.3 ms = **about 300-330 Hz** | M |
| Slice repetition rate | about 6.4-6.8 kHz | M |
| Key matrix scan | 15 columns read in the first 15 slices of a frame whenever `[0x20000042] == 0`: a full pass takes about 2.3 ms; the main loop re-arms it | M |

The refresh rate is far above flicker, so a preview needs no temporal modelling of the multiplex; per-LED brightness is just the average duty.

### 2.2 PWM mode, duty and what 253 means

* PWM mode 1, edge-aligned up-counting (CM = 000 on B0/B2/B5, B1/B3 have no CM field): output is **LOW while TC < MR, HIGH from TC = MR to the end of the cycle**; MR = 0 means **HIGH continuously** (rule 5, p.118); an MR above the cycle end never matches (output stays low until reset, rule 3).
* The firmware writes the per-LED halfword straight into the match register (`0x5D04`: key `0x5A000000` + halfword), with no inversion. So within a 128 us slice the pin is LOW for `MR` ticks (0.5 us each) and HIGH for the remaining `256 - MR` ticks (plus the ISR gap).
* The row side is driven the other way: `0x5E08` selects a row line by **BSET** (drive high) and `0x60C0` turns every row off by **BCLR**. So the LED anode is driven high through the row GPIO and the column pin sinks current: **an LED is on while its column PWM pin is LOW**, i.e. on-time = MR / 256 of the slice, and MR = 0 (pin high) is off. This agrees with the firmware's own semantics (0 = black, 253 = brightest). M-H: the polarity follows from the code; a schematic or a scope on one column pin settles it. If the polarity were reversed, "0" would be full-on, which contradicts the firmware's own black state.
* **253 as a duty cycle:** 253/256 = **98.8 %** of the 128 us timer window (column low for 126.5 us). Counting the ISR gap (about 18-28 us, during which all rows are off) the on-fraction of the real slice is about 253 x 0.5 us / 146-156 us = 81-87 %. Resolution is 256 steps (8 bit); the compose step only produces 0..253 (254/255 are never used). Hardware PWM is a pure duty comparator: **no gamma, no hidden current scaling** (the manual has no such feature, p.118-120, p.139). Average light is therefore linear in `MR`, apart from the LED's own efficiency curve. The firmware compose step (notes) is also linear (`C * P * level >> 16`, no table). So treating `pwm / 253` as linear brightness is now supported (M-H). The gap only adds a constant factor common to all LEDs, so relative brightness is unaffected.
* Maximum average duty of one colour of one LED: one slice in 21, so 253/256 x 1/21 = **4.7 %** of the time. Rows whose 15 values are all zero are skipped (row pin not set), which does not alter the other rows' brightness.
* The PWM edges of B0/B1/B2/B5 are all started within a few cycles of B3 (timers CEN-ed in order B0, B1, B2, B5, B3), so the skew between channels is below 0.1 us (M).

### 2.3 Deep-sleep clock behaviour and wake sources vs. the "first frame lost" finding

What the manual says (p.74-78): in **Deep-sleep** the core clock, all oscillators, the PLL and the peripheral clocks are stopped; flash may be powered down; SRAM, registers and pin levels are kept; the **only wake sources are GPIO interrupts, RTC, LCD, CT16B5 (with a low-speed clock) and the RESET pin** (p.76, p.78). In **Sleep** mode (PMU_CTRL = 4) the core clock stops but enabled peripheral clocks keep running, and **every** interrupt wakes it (p.74-75). The UART is not a wake source in deep sleep: its clock is off (p.78 "Peripherals: Disable HCLK"). Wake time from deep sleep is 10 us plus oscillator warm-up (IHRC: 10 us + 32 clocks = 12.67 us, p.76).

What the firmware really does (decoded from `0x234..0x2E0`, `0x1096`, `0xEEC`, `0x14052`):

1. SysTick off, IRQ19 off, timers' clock bits off, row/column pins idle, **WDT disabled** (`0x254`).
2. `0x1096`: USB interrupts off; **`SYS0_CLKCFG = 1` = ILRC** (the ~32 kHz internal low-speed RC, p.63-64), wait until status = ILRC, **PLL off, IHRC off, EHS off** (`ANBCTRL &= 0x0FFFFFEE`, PLLEN cleared).
3. `AHBCP.AHBPRE = 2` (HCLK = SYSCLK / 4, p.64) at `0x28A..0x292`.
4. `0xDBA` arms the GPIO wake edges (1.3), then `PMU_CTRL = 2` and `WFI`.
5. After wake: `PMU_CTRL = 0`, `0xEEC` re-enables IHRC (`ANBCTRL |= 1`), `0x14052` rebuilds the PLL (FLASH_LPCTRL `0x39` first, PLLCTRL `0x8002`, wait PLLRDY, `CLKCFG = 4`, wait status = 4, AHBCP = 0), then `0x13FA8`, WDT re-arm, timers, SysTick.

Findings against our notes:

* **WRONG (important): the core does not run from the 12 MHz IHRC in sleep.** It runs from the **ILRC at about 32 kHz, divided by 4, i.e. about 8 kHz HCLK**, and IHRC and PLL are both switched off before the WFI (code read above, p.62-64). The 12 MHz figure came from a misread of `CLKCFG = 1` (that value is ILRC, not IHRC, p.63).
* **WRONG: "UART interrupt stays enabled so a frame can wake the CPU".** In deep sleep the UART has no clock and is not a listed wake source (p.76, p.78). Also, the UART RX pin (`URXD2` = **P1.6**, 1.4) is **not** among the armed wake pins (P1 mask is bits 1, 2, 14, 15, 19, 1.3), so no edge on RX can wake the MCU either. A radio frame sent to a sleeping keyboard is not received at all; it is not "garbled".
* **PARTLY CONFIRMED: "first frame is lost".** It is lost, but for a different reason than "UART divisor 26 at 12 MHz = 28.8 kbaud". The wake path from the GPIO interrupt to the point where HCLK is back at 48 MHz (`AHBCP = 0` at `0x14074`) executes about 75 instructions plus exception entry/exit at roughly 8 kHz, i.e. **about 15-20 ms** (about 35 ms if the real ILRC is 16 kHz; the manual says both "about 32 kHz" and "16 KHz" on p.57; the firmware itself assumes 32000, `0x13FA8`). In that window the UART clock is 8 kHz, so a 115200-baud byte is sampled at about 19 baud (not 28.8 kbaud) and is garbage. A 34-byte frame lasts only 3 ms at 115200, so a frame the module sends right after a wake line (if it has one) falls entirely inside the slow window and is lost. The mechanism "UART IRQ wakes the CPU" is not supported; what actually wakes the CPU is one of the 9 GPIO wake pins in 1.3. M-H.
* The manual's p.76 wake-time figure of 12.67 us does not apply to the firmware, because IHRC is disabled before the sleep and the core is on ILRC. M.
* **USB suspend uses a different sleep.** `0x10C2` (called while `0x200012E8` bit 1, USB_INSTS BUS_SUSPEND, is set) writes `PMU_CTRL = 4` = **Sleep** (not deep sleep), with the same ILRC / IHRC-off switch beforehand. All interrupts, including USB BUS_WAKEUP/RESUME (bits 25/29, handler `0xF06` -> `0xEEC`), wake it (p.74-76). So in USB mode a host resume does wake the keyboard, whereas the 2.4G idle sleep (`PMU_CTRL = 2`) can only be woken by the 9 GPIO pins. M-H.
* Deep-sleep current figures (p.263): 2 uA deep sleep, 300 uA sleep at 32 kHz, 11-12 mA at 48 MHz: consistent with the firmware's choices.
* The post-wake pre-set `[0x2000010A] = 0x118` (about 2 s to the first battery read) and `[0x20000108] = 100` are firmware logic, NOT COVERED.

### 2.4 UART baud versus divisor 0x1A

Manual 15.5 (p.178): `baud = UART_PCLK / (Oversampling x (256 x DLM + DLL) x (1 + DIVADDVAL / MULVAL))`. Firmware: DLM = 0, DLL = 26, FD = 0 (DIVADDVAL = 0, fractional divider disabled, OVER8 = 0 so oversampling 16), PCLK = HCLK = 48 MHz:

* `48 000 000 / (16 x 26) = 115 384.6 baud`, error +0.16 % against 115 200. Same error the manual quotes for its own 115200 example (p.179, 115 384, 0.16 %). **CONFIRMED (H)**, as long as HCLK is 48 MHz.
* At HCLK = 12 MHz it would be 28 846 baud (the notes' 28.8 kbaud arithmetic is right); at the real sleep clock (about 8 kHz) about 19 baud. The first claim of the notes depends on the 12 MHz assumption, which is wrong (2.3).
* 8N1 with 1-byte FIFO trigger, DLL/DLM written with DLAB = 1 as required (p.185).

### 2.5 SysTick and "real time" summary

SysTick 0.5 ms (1.6). Tick fan-out, 100 ms flag, sleep timers (100 ms units) follow from it and are unchanged. SysTick does not count in sleep; the firmware's idle counters (`[0x20000100]`, 100 ms units) stop with it, which matches the observation that the idle timer only runs while the CPU is awake.

## 3. Firmware behaviour the manual contradicts or newly explains

Ranked per use case. "Impact" = how much it matters.

### (a) Accurate lighting preview

1. **High, new:** slice time is 128 us timer + ISR (about 146-156 us), frame about 3.0-3.3 ms, about 300-330 Hz refresh (2.1). Confidence M for the ISR part; the 128 us part is H. A preview does not need it, but it fixes the "real time per LED slice" and "refresh rate" open items. Settled by a logic analyzer or scope on one row pin (expect a ~146-156 us pulse train).
2. **High, new:** `pwm` is an on-time fraction `MR/256` of the slice with the column pin as a current sink; max value 253 = 98.8 % of the slice and 4.7 % of the frame per colour (2.2). Brightness is linear in duty (no gamma in hardware or firmware). Settled for absolute polarity by a schematic or scope; the relative model (linear in `pwm/253`) holds either way.
3. **Medium, correction:** `0x40042000` is PFPA, not a timer. It gives the actual column pins (1.4), which is useful for a board-level model, not for lighting maths.
4. **Medium, new:** 17 PWM channels are enabled (4 + 7 + 4 + 2), the last two (CT16B5 PWM2/PWM3 = P1.0, P1.18) never receive non-zero values (always high while enabled). If they drive LEDs they are permanently off (sink polarity), consistent with 15 columns. M.
5. **Low:** the key scan occupies the first 15 slices and lengthens them (about +10 us), so slices 0-14 are about 7 % longer than slices 15-20 when a scan is pending. Invisible.

### (b) 2.4G sleep and keep-alive logic

1. **High:** the UART is dead in deep sleep and RX is not a wake pin: a radio frame cannot wake the keyboard; only the 9 GPIO pins (P0.10, P0.18, P0.19, P1.1, P1.2, P1.14, P1.15, P1.19, P3.19) can (2.3). The "first frame lost" observation is real, but the cause is the **~15-20 ms slow-clock wake window** (core on ILRC/4), not a baud mismatch at 12 MHz. The "probe with 0x02, retry at 0.5 s" plan in FIRMWARE_NOTES stays valid; the explanation text should change. Whether the module has a dedicated wake line (one of the three both-edge/edge pins) is NOT COVERED by the manual; a board netlist or a logic capture settles it. The both-edge pins P0.10, P1.1 and P1.2 are good candidates for non-key events (charger/VBUS/module).
2. **High:** the core is on ILRC / 4 (about 8 kHz) from the sleep entry until `0x14074` of the wake path. Anything the app sends right after "FF 01" (awake notification) is processed only after PLL is back; a frame sent earlier than about 20 ms after the wake event is lost. Add a 50 ms guard after a wake event before sending. M.
3. **Medium:** the WDT is disabled before sleep and re-armed after (so no watchdog resets during sleep). Timeout when awake is about 250 ms (2.0 above), so a long USB/flash operation must feed it (flash erase already does, p.251 rule).
4. **Medium, USB mode:** suspend sleep is Sleep mode (PMU_CTRL = 4), woken by any interrupt; 2.4G sleep is Deep-sleep. NOTES' "USB mode never sleeps in practice" remains true for hosts that do not suspend HID.
5. **Low:** IRQ0 (NDT noise detect) is armed and can set `[0x20000026]`, which blocks entering sleep for 45 ms after a noise event (90 SysTick ticks at 0.5 ms) once the flag clears; the status register is cleared with a write of 0 whereas the manual says write 1. Could keep the flag set forever after the first noise event (M); the main effect would be "never sleeps again until reset". Settled by reading `0x40060028/2C` on hardware (read-only access, not done here).

### (c) A future virtual keyboard emulator: peripherals to model

Needed for the firmware to boot and run without hacks (everything below has exact register semantics in the manual; page refs in section 1):

1. **SYS0/SYS1**: ANBCTRL/PLLCTRL/CSST/CLKCFG/AHBCP with PLLRDY and SYSCLKST following the selected value; AHBCLKEN as plain storage (reads 0 when a clock is off, p.69, may matter); PRST not used.
2. **FMC**: LPCTRL (key check), STATUS BUSY/ERR, CTRL PG/PER/START, ADDR (8-byte aligned), DATA; program only erased words, erase to 0xFF in 1 KB pages (p.251-256). Reject below `0x8000` is firmware logic, not hardware.
3. **PMU_CTRL + WFI**: Sleep (4) vs Deep-sleep (2) with the wake-source rules (2.3); SysTick frozen while asleep.
4. **NVIC + SysTick** (p.40-46).
5. **GPIO0-3** with BSET/BCLR, edge/both-edge/level interrupt flags (RIS/IC/IE) and the three port IRQs; **PFPA** only as pin routing (UART2 P1.6/P1.7, SPI0/SPI1, the PWM pins).
6. **CT16B0/1/2/3/5**: up-counting TC with PRE, MR0 match + reset + IRQ for B3, PWM mode 1 with IOEN gating, CRST/CEN self-clear (p.116-147). That is enough to reproduce the LED waveforms and the slice cadence.
7. **UART2**: 16550-style registers, 1-byte FIFO trigger, INTID encoding, LS THRE/TEMT, auto-baud interrupt bits as inert (p.176-188).
8. **SPI0 (with DMA complete IRQ)** and **SPI1** (external flash/panel), **USB device** (INTEN, INSTS/INSTSC with write-1-clear, CFG, EPnCTL with ENDP_EN/STATE/CNT, EPnBUFOS, 512-byte SRAM and the RWADDR/RWDATA/RWSTATUS FIFO window with self-clearing W_STATUS/R_STATUS), **WDT** (reset after (TC+1) x 128 / ILRC).
9. **NDT** status register can stay at 0 (no noise); **LCD_CTRL** write is write-only boilerplate; I2C/RTC/battery are GPIO plus an external device model (outside this manual).
10. The ROM bootloader jump (`0x1FFF0301`) needs a stub or a "device entered bootloader" event.

## 4. Remaining uncertainties and what would settle them

| Item | State | What settles it |
|---|---|---|
| Absolute column polarity and "on = pin low" | M-H from code (rows BSET, columns PWM mode 1) | Schematic or scope on one column and one row pin |
| Real slice length (146-156 us) | M, emulator cycle model without flash wait states | Scope/logic analyzer on a row pin |
| ILRC real frequency (16 vs 32 kHz in the manual, 32000 in firmware) | L-M | Wake-latency measurement, or the electrical table p.265 characteristic graphs |
| Which pin (if any) the radio module uses to wake the MCU | not covered | Board netlist, or logic capture of the nine wake pins during a radio write to a sleeping keyboard |
| `FLASH_LPCTRL = 0x31` at reset | manual lists only 0x00/0x29/0x39 | Probably a vendor default accepted by silicon; no action |
| NDT flag clearing | write 0 vs manual write-1 | Read `0x4006002C` over several seconds on a live board; not done |
| Chip is SN32F299F | M-H (P3.19 etc.) | Chip marking or SWD/ICP ID |
| UART PCLK = HCLK | M-H (no prescaler register, p.19, p.70-71) | None needed unless baud errors appear |

## 5. Suggested corrections to existing notes (not applied)

* FIRMWARE_NOTES, sleep section: replace "12 MHz internal oscillator" by "ILRC (~32 kHz) / 4, IHRC and PLL off"; replace "UART interrupt can wake" by "only GPIO wake pins (list in 1.3); UART clock is stopped"; keep the "first frame is lost" conclusion but give the ~15-20 ms slow-clock window as the reason.
* FIRMWARE_MAP rows: IRQ0 = NDT noise detect; IRQ6 = SPI0 DMA-complete (panel), not UART; `0x40042000` = PFPA; `0x40034000` = LCD_CTRL; `0x40062000` = FMC with key 0x5AFA; USB `0x18A6` = EP0_IN, `0x194C` = EP0_OUT; `0xC4C` = EPnBUFOS offset; USB stubs clear INSTSC flags; "P4" = P3.
* FIRMWARE_MAP_2 section 5 and section 10 items 1-2 can now be marked answered (sections 2.1-2.2 above, with the measurement caveat).
