# Part reference

Generated from the renderer itself (`wokwi-diagram --pins all`) plus the attribute
tables of the Wokwi docs. Pin names here are exactly what goes into `connections`
("partId:PIN"). For pin **coordinates** run `wokwi-diagram --pins <type>`.

`source` tells you how the part is drawn:
- **element** – official Wokwi Elements drawing (exact geometry, same as wokwi.com).
- **builtin** – drawing shipped with this skill; pin names match Wokwi, geometry is a close
  approximation, so on wokwi.com a wire end may need a small nudge.
- **text** – a free text label (`attrs.text`).
- **generic** – no drawing available; rendered as a labelled module with the documented
  pin names. Fine for documentation, but prefer an element/builtin part when one fits.
- **custom** – a part you created (`boards/<name>/board.json` + `board.svg` next to the
  diagram, or in the per-user library); not listed here, see "Custom parts" in SKILL.md.

Pins that change with attributes: `wokwi-lcd1602` / `wokwi-lcd2004` with
`"attrs": { "pins": "i2c" }` have only `GND, VCC, SDA, SCL` (use this for I2C backpack LCDs).

Board types (`board-esp32-devkit-c-v4`, `board-ssd1306`, `board-pi-pico-w`,
`board-esp32-s3-devkitc-1`, `board-xiao-esp32-c3`, `board-stm32-bluepill`, ...) render with
their real drawings only after `wokwi-diagram --setup-boards`; before that the common ones fall back
to a generic module (`board-ssd1306`, `board-bmp180`, `board-mfrc522`, ...) and the rest to a
placeholder. Run `wokwi-diagram --list` to see what is available right now.

### board-waveshare-esp32-c6-pico
source: builtin (generated; not a wokwi.com part) | size: 79 x 193 px
pins: VBUS, VSYS, GND.1, 3V3_EN, 3V3, 0, 1, GND.2, 2, 3, RUN, EXIO1, GND.3, 23, 22, EXIO2, EXIO3, GND.4, EXIO4, EXIO5, 16, 17, GND.5, 4, 5, 6, 7, GND.6, 14, 15, 8, 9, GND.7, 18, 19, 20, 21, GND.8, EXIO6, EXIO7
notes: drawn as on Waveshare's pinout image (left column = header pins 40..21, right = 1..20). GPIO pins are named by number. GPIO22/23 are the onboard I2C bus to the TCA9554 (EXIO1-7); GPIO8 = RGB LED, GPIO9 = BOOT.

### board-waveshare-rp2040-zero
source: builtin (generated; not a wokwi.com part) | size: 68 x 89 px
pins: 5V, GND, 3V3, GP29, GP28, GP27, GP26, GP15, GP14, GP0 .. GP8, GP13, GP12, GP11, GP10, GP9
notes: top view, USB-C up, as on Waveshare's pinout image: left header 5V..GP14, right header GP0..GP8, castellated bottom edge GP13..GP9 (left to right). Silkscreen shows pin numbers only; render with `--labels` to show GPn names at wire ends. Underside pads (GND, GP17..GP25) are not drawn; GP16 is the onboard WS2812.

### board-bigtreetech-tmc2209
source: builtin (generated; not a wokwi.com part) | size: 58 x 77 px
pins: EN, MS1, MS2, PDN, PDN.2, CLK, STEP, DIR (left, J1), VM, GND.1, A2, A1, B1, B2, VDD, GND.2 (right, J2)
notes: BIGTREETECH TMC2209 V1.3 StepStick, top view (potentiometer next to VM). Same footprint and pin positions as wokwi-a4988. VDD is the logic supply (VCC_IO); GND.1 is the motor-side ground, GND.2 the logic-side ground (same net on the module). Rotate 270 to get control pins on the bottom edge and VM/motor/VDD pins on the top edge.

### board-as5600
source: builtin (generated; not a wokwi.com part) | size: 87 x 87 px
pins: VCC, OUT, GND (left), DIR, SCL, SDA, GPO (right)
notes: common square AS5600 magnetic encoder breakout; GPO is the chip's PGO pin, OUT its analog/PWM output. Header positions are simplified to the board edges and inset 12 px, so wires enter the outline. Dashed circle = magnet position.

### rotary-switch-1p<N>t (N = 2..12, e.g. rotary-switch-1p6t)
source: builtin (generated; not a wokwi.com part) | size: 84 x 77 px for N <= 6, wider above
pins: C, 1 .. N (legs on the top edge; place below the board). C is the common pole.

### connector-1x<N> (N = 1..20, e.g. connector-1x4)
source: builtin (generated; not a wokwi.com part) | size: 26 x (9.6 * (N - 1) + 9.6) px
pins: 1.l .. N.l (cable side, left edge), 1.r .. N.r (mating side, right edge); `i.l` and `i.r` are the same contact. Contacts are 9.6 px (2.54 mm) apart, so the right pins line up with a board header when the connector's top is 4.8 px above the first header pin.

### board-bmp180
source: generic | size: 70 x 62 px
pins: VCC, GND, SCL, SDA
attrs: temperature="24" (Initial temperature value (celsius)); pressure="101325" (Initial pressure value (pascals))

### board-grove-oled-sh1107
source: generic | size: 139 x 62 px
pins: GND, VCC, SDA, SCL

### board-mfrc522
source: generic | size: 93 x 62 px
pins: SDA, SCK, MOSI, MISO, IRQ, GND, RST, 3.3V
attrs: uid="" (Custom UID (for Blue Card only))

### board-ssd1306
source: generic | size: 70 x 62 px
pins: GND, VCC, SCL, SDA
attrs: i2cAddress="0x3c" (I2C address of the display)

### wokwi-74hc165
source: builtin | size: 75 x 32 px
pins: PL, CP, D4, D5, D6, D7, Q7_N, GND, Q7, DS, D0, D1, D2, D3, CE, VCC

### wokwi-74hc595
source: builtin | size: 75 x 32 px
pins: Q1, Q2, Q3, Q4, Q5, Q6, Q7, GND, Q7S, MR, SHCP, STCP, OE, DS, Q0, VCC

### wokwi-7segment
source: element | size: 47 x 83 px
pins: COM.1, COM.2, A, B, C, D, E, F, G, DP
attrs: common="anode" (The common pin: "cathode" or "anode"); digits="1" (Number of digits: "1", "2", "3" or "4"); colon="" (Set to "1" to show the colon (clock mode)); color="red" (The color of the segment LEDs)

### wokwi-a4988
source: builtin | size: 57 x 77 px
pins: ENABLE, MS1, MS2, MS3, RESET, SLEEP, STEP, DIR, VMOT, GND.1, 2B, 2A, 1A, 1B, VDD, GND.2

### wokwi-analog-joystick
source: element | size: 103 x 120 px
pins: VCC, VERT, HORZ, SEL, GND
attrs: bounce="" (Set to "0" to disable bouncing)

### wokwi-arduino-mega
source: element | size: 388 x 192 px
pins: SCL, SDA, AREF, GND.1, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 14, 15, 16, 17, 18, 19, 20, 21, 5V.1, 5V.2, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, GND.4, GND.5, IOREF, RESET, 3.3V, 5V, GND.2, GND.3, VIN, A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13, A14, A15

### wokwi-arduino-nano
source: element | size: 170 x 67 px
pins: 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, GND.2, RESET.2, 0, 1, 13, 3.3V, AREF, A0, A1, A2, A3, A4, A5, A6, A7, 5V, RESET, GND.1, VIN, 12.2, 5V.2, 13.2, 11.2, RESET.3, GND.3

### wokwi-arduino-uno
source: element | size: 274 x 202 px
pins: A5.2, A4.2, AREF, GND.1, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, IOREF, RESET, 3.3V, 5V, GND.2, GND.3, VIN, A0, A1, A2, A3, A4, A5
attrs: frequency="16m" (MCU clock frequency, in hertz. Common values: "8m", "16m", and "20m")

### wokwi-attiny85
source: builtin | size: 35 x 32 px
pins: PB5, PB3, PB4, GND, VCC, PB2, PB1, PB0
attrs: frequency="8m" (MCU clock frequency, in hertz. Common values: "1m", "8m", "16m", an...)

### wokwi-biaxial-stepper
source: element | size: 212 x 255 px
pins: A1-, A1+, B1+, B1-, A2-, A2+, B2+, B2-
attrs: outerHandLength="30" (The length of the outer shaft's hand, between "20" and "70"); outerHandColor="gold" (The color of the outer shaft's hand); outerHandShape="plain" (The shape of the outer shaft's hand: "plain", "arrow", or "ornate"); innerHandLength="30" (The length of the inner shaft's hand, between "20" and "70"); innerHandColor="silver" (The color of the inner shaft's hand); innerHandShape="plain" (The shape of the inner shaft's hand: "plain", "arrow", or "ornate")

### wokwi-big-sound-sensor
source: element | size: 140 x 50 px
pins: AOUT, GND, VCC, DOUT

### wokwi-breadboard
source: builtin | size: 646 x 198 px
pins: <col>t.a..e, <col>b.f..j, tp.N, tn.N, bn.N, bp.N

### wokwi-breadboard-half
source: builtin | size: 330 x 198 px
pins: <col>t.a..e, <col>b.f..j, tp.N, tn.N, bn.N, bp.N

### wokwi-breadboard-mini
source: builtin | size: 205 x 136 px
pins: <col>t.a..e, <col>b.f..j

### wokwi-buzzer
source: element | size: 75 x 84 px
pins: 1, 2
attrs: mode="smooth" (Buzzer operation mode: "smooth" or "accurate"); volume="1.0" (Volume (loudness) of the sound, between "0.01" and "1.0")

### wokwi-clock-generator
source: generic | size: 125 x 62 px
pins: CLK
attrs: frequency="10k" (Set the frequency of the generator (in Hz))

### wokwi-dht22
source: element | size: 57 x 117 px
pins: VCC, SDA, NC, GND
attrs: temperature="24" (Initial temperature value (celsius)); humidity="40" (Initial relative humidity value (percentage))

### wokwi-dip-switch-8
source: element | size: 83 x 55 px
pins: 1a, 2a, 3a, 4a, 5a, 6a, 7a, 8a, 8b, 7b, 6b, 5b, 4b, 3b, 2b, 1b

### wokwi-ds1307
source: element | size: 98 x 84 px
pins: GND, 5V, SDA, SCL, SQW
attrs: initTime="now" (Initial time of the RTC: "0", "now", or a valid ISO 8601 date string)

### wokwi-ds18b20
source: generic | size: 70 x 62 px
pins: GND, DQ, VCC
attrs: temperature="22" (Initial temperature value (celsius)); deviceID="010203040506" (12-character hex device ID for the 1-Wire address); familyCode="28" (1-Wire family code)

### wokwi-esp32-devkit-v1
source: element | size: 107 x 204 px
pins: VIN, GND.2, D13, D12, D14, D27, D26, D25, D33, D32, D35, D34, VN, VP, EN, 3V3, GND.1, D15, D2, D4, RX2, TX2, D5, D18, D19, D21, RX0, TX0, D22, D23

### wokwi-flame-sensor
source: element | size: 200 x 61 px
pins: VCC, GND, DOUT, AOUT

### wokwi-franzininho
source: element | size: 242 x 113 px
pins: GND.1, VCC.1, PB4, PB5, PB3, PB2, PB1, PB0, VIN, GND.2, VCC.2

### wokwi-gas-sensor
source: element | size: 137 x 63 px
pins: AOUT, DOUT, GND, VCC
attrs: ppm="400" (Initial gas concentration (in parts per million)); threshold="4.4" (Digital output threshold voltage)

### wokwi-hc-sr04
source: element | size: 170 x 94 px
pins: VCC, TRIG, ECHO, GND
attrs: distance="400" (Initial distance value, in centimeters)

### wokwi-heart-beat-sensor
source: element | size: 88 x 79 px
pins: GND, VCC, OUT

### wokwi-hx711
source: element | size: 219 x 163 px
pins: VCC, DT, SCK, GND
attrs: type="50kg" (Either "50kg" (default), "5kg", or "gauge")

### wokwi-ili9341
source: element | size: 176 x 297 px
pins: VCC, GND, CS, RST, D/C, MOSI, SCK, LED, MISO
attrs: flipHorizontal="" (Set to "1" to flip the display horizontally); flipVertical="" (Set to "1" to flip the display vertically); swapXY="" (Set to "1" to change the orientation of the display (some LCD panel...)

### wokwi-ir-receiver
source: element | size: 61 x 89 px
pins: GND, VCC, DAT

### wokwi-ir-remote
source: element | size: 151 x 316 px
pins: (none)

### wokwi-ks2e-m-dc5
source: element | size: 79 x 38 px
pins: NO2, NC2, P2, COIL2, NO1, NC1, P1, COIL1

### wokwi-ky-040
source: element | size: 116 x 70 px
pins: CLK, DT, SW, VCC, GND

### wokwi-lcd1602
source: element | size: 302 x 136 px
pins: VSS, VDD, V0, RS, RW, E, D0, D1, D2, D3, D4, D5, D6, D7, A, K
attrs: pins="full" (Set to "i2c" for I2C configuration); i2cAddress="0x27" (I2C address (I2C configuration)); color="black" (The color of the text); background="green" (The color of the backlight); variant="A00" (Font variant: "A00" or "A02" (see below))

### wokwi-lcd2004
source: element | size: 355 x 180 px
pins: VSS, VDD, V0, RS, RW, E, D0, D1, D2, D3, D4, D5, D6, D7, A, K

### wokwi-led
source: element | size: 40 x 50 px
pins: A, C
attrs: color="red" (The color of the LED body); lightColor=depends on the color (The color of the light); label= (Text that appears below the led); gamma="2.8" (Gamma correction factor); flip="" (Flips the led horizontally); fps="80" (Brightness averaging rate)

### wokwi-led-bar-graph
source: element | size: 38 x 96 px
pins: A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, C1, C2, C3, C4, C5, C6, C7, C8, C9, C10
attrs: color="red" (The color of the LED body, or one of the special values "GYR" / "BCYR")

### wokwi-led-matrix
source: generic | size: 90 x 62 px
pins: VDD, DIN, VSS, DOUT
attrs: rows="8" (Number of rows); cols="8" (Number of columns); layout="" (Pixel wiring pattern (see below)); brightness="1" (Brightness multiplier); pixelShape="" (Pixel rendering shape: "square", "circle", or ""); pixelSize="5050" (LED package size: "5050", "3535", or "2020")

### wokwi-led-ring
source: element | size: 142 x 153 px
pins: GND, VCC, DIN, DOUT
attrs: pixels="16" (Number of LEDs in the ring)

### wokwi-led-strip
source: generic | size: 83 x 62 px
pins: VDD, DIN, VSS, VDD.2, DOUT, VSS.2
attrs: pixels="8" (Number of LEDs in the strip); pixelShape="" (Pixel rendering shape: "square", "circle", or ""); pixelSize="5050" (LED package size: "5050", "3535", or "2020")

### wokwi-logic-analyzer
source: generic | size: 118 x 62 px
pins: D0, D1, D2, D3, D4, D5, D6, D7, GND
attrs: bufferSize="1000000" (Maximum number of samples to collect); channelNames="D0,D1,D2,D3,D4,D5,D6,D7" (Comma-separated list of channel names for the VCD file); filename="wokwi-logic" (Name of the recording file, without the extension); triggerMode="off" (Trigger mode: "off", "level" or "edge"); triggerLevel="high" ("high" or "low"); triggerPin="D7" ("D0" … "D7")

### wokwi-max7219-matrix
source: generic | size: 118 x 62 px
pins: VCC, GND, DIN, CS, CLK, DOUT
attrs: chain="1" (How many units to chain together); color="red" (LED color (when lit)); layout="parola" (Matrix connection layout: "parola" or "fc16")

### wokwi-membrane-keypad
source: element | size: 266 x 287 px
pins: R1, R2, R3, R4, C1, C2, C3, C4
attrs: columns="4" (Number of columns: "3" or "4"); keys=["1", "2", "3", "A", "4", "5", "6", "B", "7", "8", "9", "C", "*", "0", "#", "D"] (Labels for the keys)

### wokwi-microsd-card
source: element | size: 82 x 77 px
pins: CD, DO, GND, SCK, VCC, DI, CS

### wokwi-mpu6050
source: element | size: 82 x 61 px
pins: INT, AD0, XCL, XDA, SDA, SCL, GND, VCC
attrs: accelX="0" (Initial x acceleration value (g)); accelY="0" (Initial y acceleration value (g)); accelZ="1" (Initial z acceleration value (g)); rotationX="0" (Initial x rotation value (deg/sec)); rotationY="0" (Initial y rotation value (deg/sec)); rotationZ="0" (Initial z rotation value (deg/sec)); temperature="24" (Initial temperature value (celsius))

### wokwi-nano-rp2040-connect
source: element | size: 168 x 68 px
pins: D12, D11, D10, D9, D8, D7, D6, D5, D4, D3, D2, GND.1, RESET, RX, TX, D13, 3.3V, AREF, A0, A1, A2, A3, A4, A5, A6, A7, 5V, RESET.2, GND.2, VIN

### wokwi-neopixel
source: element | size: 21 x 19 px
pins: VDD, DOUT, VSS, DIN

### wokwi-neopixel-matrix
source: element | size: 198 x 178 px
pins: GND, VCC, DIN, DOUT

### wokwi-nlsf595
source: generic | size: 170 x 62 px
pins: SI, SCK, RCK, OE, QA, QB, QC, QD, QE, QF, QG, QH, SQH, SCLR, GND, VCC

### wokwi-nokia-5110-screen
source: generic | size: 139 x 62 px
pins: RST, CE, DC, DIN, CLK, VCC, BL, GND

### wokwi-ntc-temperature-sensor
source: element | size: 135 x 72 px
pins: GND, VCC, OUT
attrs: temperature="24" (Initial temperature value (celsius)); beta="3950" (The beta coefficient of the thermistor)

### wokwi-photoresistor-sensor
source: element | size: 174 x 61 px
pins: VCC, GND, DO, AO
attrs: lux="500" (Initial light value (lux)); threshold="2.5" (Digital output threshold voltage); rl10="50" (LDR resistance @ 10lux (in kilo-ohms)); gamma="0.7" (Slope of the log(R) / log(lux) graph)

### wokwi-pi-pico
source: builtin | size: 79 x 200 px
pins: GP0, GP1, GND.1, GP2, GP3, GP4, GP5, GND.2, GP6, GP7, GP8, GP9, GND.3, GP10, GP11, GP12, GP13, GND.4, GP14, GP15, GP16, GP17, GND.5, GP18, GP19, GP20, GP21, GND.6, GP22, RUN, GP26, GP27, GND.7, GP28, ADC_VREF, 3V3, 3V3_EN, GND.8, VSYS, VBUS

### wokwi-pir-motion-sensor
source: element | size: 91 x 92 px
pins: VCC, OUT, GND
attrs: delayTime="5" (The number of seconds OUT pin will stay high); inhibitTime="1.2" (The number of seconds the sensor will ignore motion when OUT return...); retrigger="" (Set to "0" to disable retriggering)

### wokwi-potentiometer
source: element | size: 77 x 77 px
pins: GND, SIG, VCC
attrs: value="0" (Initial value of the potentiometer, between 0 and 1023)

### wokwi-pushbutton
source: element | size: 67 x 48 px
pins: 1.l, 2.l, 1.r, 2.r
attrs: color="red" (The color of the push button); xray="" (Show internal wiring: "1" or ""); label="" (Text that appears below the button); key= (Keyboard shortcut for button); bounce="" (Set to "0" to disable bouncing)

### wokwi-pushbutton-6mm
source: element | size: 28 x 26 px
pins: 1.l, 2.l, 1.r, 2.r

### wokwi-relay-module
source: builtin | size: 128 x 58 px
pins: VCC, GND, IN, NC, COM, NO
attrs: transistor="npn" ("npn" (active-high) or "pnp" (active-low))

### wokwi-resistor
source: element | size: 59 x 14 px
pins: 1, 2
attrs: value="1000" (Resistance, in ohms)

### wokwi-rgb-led
source: element | size: 42 x 73 px
pins: R, COM, G, B
attrs: common="anode" (The common pin type: "cathode" or "anode")

### wokwi-rotary-dialer
source: element | size: 267 x 287 px
pins: GND, DIAL, PULSE

### wokwi-servo
source: element | size: 170 x 120 px
pins: GND, V+, PWM
attrs: horn="single" (Horn type: "single", "double" or "cross"); hornColor="#ccc" (The color of the servo's horn)

### wokwi-slide-potentiometer
source: element | size: 209 x 111 px
pins: VCC, SIG, GND
attrs: value="0" (Initial value of the potentiometer, between 0 and 1023); travelLength="30" (Travel length of the tip (mm). Controls the width of the potentiome...)

### wokwi-slide-switch
source: element | size: 33 x 36 px
pins: 1, 2, 3
attrs: value="" (Initial position of the slide switch:<br/>"" for left, "1" for right); bounce="" (Set to "0" to disable bouncing)

### wokwi-small-sound-sensor
source: element | size: 133 x 50 px
pins: AOUT, GND, VCC, DOUT

### wokwi-ssd1306
source: element | size: 150 x 120 px
pins: DATA, CLK, DC, RST, CS, 3V3, VIN, GND
attrs: i2cAddress="0x3c" (I2C address of the display)

### wokwi-stepper-motor
source: element | size: 220 x 235 px
pins: A-, A+, B+, B-
attrs: arrow="" (Displays an arrow to indicate the position of the stepper. Set to t...); display="steps" (What number to display on the stepper? Valid values "steps", "angle...); gearRatio="1:1" (The gear ratio of the motor. set to "1:1" for 200 steps/revolution,...); size="23" (The NEMA standard size of the motor. Valid values: "8", "11", "14",...)

### wokwi-text
source: text | size: 0 x 0 px
pins: (none)
attrs: text="" (The text to display (multi-line supported))

### wokwi-tilt-switch
source: element | size: 88 x 56 px
pins: GND, VCC, OUT

### wokwi-tm1637-7segment
source: builtin | size: 175 x 87 px
pins: CLK, DIO, VCC, GND
attrs: color="red" (The color of the segment LEDs); type="colon" ("colon" for the module with a colon between the digits, "dp" for th...)
