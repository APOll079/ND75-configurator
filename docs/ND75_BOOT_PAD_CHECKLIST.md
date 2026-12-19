# ND75 BOOT pad and SWD pad checklist (owner, ISO board)

Goal: find out whether your board has a hardware way into the Sonix ROM
bootloader (a BOOT pad or a pair of pads to bridge), and whether SWD pads
exist. This is look-and-measure only. Do not flash anything and do not run the
vendor updater while doing this.

What is already known (from other Sonix keyboards, not yet proven on the ND75):
* An Ajazz AK820 Pro (SN32F299 clone) has two pads under the space bar. Bridging
  them while plugging in USB gives the ROM bootloader (USB ID 0C45:7140).
  Source: github.com/fpb/ajazz-ak820-pro README.
* SonixQMK's dumper tool (SN32F248/248B) needs three things on the board:
  SWCLK, SWDIO and BOOT, plus 3.3 V and GND. BOOT is tied to GND for that.
  Source: github.com/SonixQMK/sonix_dumper.
* No source gives the BOOT pin number for the SN32F290. Do not guess it.

## Before you start
1. Unplug USB. Switch the keyboard off if it has a switch. Turn Bluetooth and
   2.4G off. Take the battery connector off the board if you can reach it.
2. Work on a table, touch a metal part of a desk lamp or radiator first to
   discharge static. Use plastic tweezers or a plastic spudger.
3. Take photos of the whole case and screw positions before opening.

## Photos to take (bright light, close, sharp)
1. Top of the main PCB, whole board, with the plate and foam removed.
2. Bottom of the main PCB, whole board.
3. The main chip: top view, readable text (should say SN32F290 or similar).
   Add a photo of where pin 1 (the dot) is.
4. Any group of small round pads or a 2 to 5 pin header near the chip.
5. The area under the space bar and under the switch plate foam. Lift foam
   gently; some boards cover the pads with tape or foam (as on the AK820).
6. Any pads with printed names: BOOT, B, ISP, SWC, SWD, SWCLK, SWDIO, RST, 3V3,
   GND, TP1, TP2 and so on. Photo both sides.

## Measurements (multimeter, unplugged unless stated)
Use the continuity or diode setting and a very fine probe tip. Touch only one
pad at a time and never slip between two neighbours.
1. Find a GND point (USB shield or a big screw pad). Confirm with continuity
   against the USB shell.
2. For each candidate pad: write down if it beeps to GND, and if it beeps to a
   chip leg. Put the black probe on GND and the red on the pad.
3. A BOOT pad usually connects to one chip pin and to a resistor, and sits
   high (3.3 V) or low at rest. Record which.
4. With USB plugged in and the keyboard powered (voltage mode, red probe on pad,
   black on GND) read each candidate pad once. Write down 0 V, about 3.3 V, or
   other. Remove the probe before moving it.
5. SWD: look for two or three adjacent pads or test points. They should
   continuity-test to chip pins, not to the matrix. Write the chip pin number
   each one reaches (count from the pin-1 dot).

## What not to do
* Do not short anything to 3.3 V, 5 V or the battery. Only ever bridge a pad
  pair to GND or to each other, and only after the maintainer confirms which
  pads.
* Do not bridge two pads while the battery is connected or while measuring.
* Do not use a metal screwdriver across pads. Do not heat or desolder pads.
* Do not run the vendor updater, any flashing tool or any "bootloader"
  command while the board is open.
* Do not connect an SWD probe or a USB-serial adapter yet.
* Do not pull up the Bluetooth/2.4G module, the screen cable or the flat
  cable of the display with force.

## What to send back
All photos, your pad notes (name, GND/3.3 V/other, chip pin number) and the
exact text printed on the main chip. A test bridge, if any, will be decided
only after this review.
