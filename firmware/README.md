# Firmware (ESP32-S3)

Arduino sketch for the Fader Console PCB v1.4 with an **ESP32-S3-DevKitC-1 N16R8**.

| File | What it does |
|---|---|
| `FaderConsole.ino` | Start-up, main loop, menu, switching modes |
| `VolumeMode.*` | **PC volume controller** mode |
| `SmartHomeMode.*`, `HomeAssistant.*` | **Smart home** mode (Home Assistant) |
| `MotorFaders.*` | Motor fader control (its own task on core 1, 1 kHz) |
| `PcLink.*` | Link to the PC app: USB or Bluetooth LE |
| `Net.*` | Wi-Fi and the setup web page |
| `OtaUpdate.*` | Updates itself from this repo's GitHub releases |
| `Screens.*`, `Ui.*`, `Icons.*` | The 5 screens, layouts, app icons |
| `Inputs.*`, `Leds.*`, `I2CBus.*` | Encoder, button board, RGB LEDs, I2C |
| `WsClient.*` | Small WebSocket client (Home Assistant) |
| `Config.h`, `Settings.*` | Pins, saved settings |
| `partitions.csv` | Flash layout: two 4 MB app slots for updates + storage for icons |

## First flash (USB)

After this, updates install themselves over Wi-Fi.

1. **Arduino IDE 2**, Boards Manager: install **esp32 by Espressif, version 3.3.x**. The release builds use 3.3.13.
2. Library Manager, install:
   - Adafruit GFX Library
   - Adafruit ST7735 and ST7789 Library
   - Adafruit ILI9341
   - Adafruit BusIO
   - Adafruit NeoPixel
   - ArduinoJson (7.x)
3. Tools menu:

   | Setting | Value |
   |---|---|
   | Board | **ESP32S3 Dev Module** |
   | Flash Size | **16MB** |
   | PSRAM | **OPI PSRAM** |
   | Partition Scheme | **Custom** |
   | USB Mode | **Hardware CDC and JTAG** |
   | USB CDC On Boot | **Enabled** |

4. Plug in the ESP32's **USB** port (not the one labelled COM/UART) and upload.

Or skip the IDE: download `fader-console-esp32s3-full.bin` from the latest release and flash it at offset `0x0` with any ESP flashing tool, e.g. `esptool.py write_flash 0x0 fader-console-esp32s3-full.bin`.

## Hardware test (new boards)

`HardwareTest/` is a separate sketch for checking a newly built board. Flash it, work through the checks, then flash `FaderConsole` again.

1. Flash it:
   - **Arduino IDE:** open `firmware/HardwareTest/HardwareTest.ino`. Use the same libraries and Tools settings as above, except **Partition Scheme: Default 4MB with spiffs** (the test has no partition table of its own). It needs Adafruit GFX, Adafruit ST7735 and ST7789, Adafruit ILI9341, Adafruit BusIO and Adafruit NeoPixel.
   - **Or** flash `fader-console-hardware-test-esp32s3-full.bin` from a release at offset `0x0`.
2. Open the Serial Monitor at **115200** baud. It prints a `PASS` / `FAIL` line for:
   - the chip, flash (16 MB) and PSRAM (8 MB);
   - the I2C pull-ups, the devices found on I2C, and the MCP23017 I/O chip at 0x20.
3. Check by eye:
   - each 0.96" screen shows its own colour (1 red, 2 green, 3 blue, 4 yellow), its number and a white edge all round;
   - the main screen shows RED, GREEN and BLUE bars in those colours, with a white edge all round.
   
   The main screen defaults to the 2.8" / 3.2" ILI9341 (240×320). For the 3.5" ST7796 (320×480), type `M`. If the colours are wrong, type `i` (small screens) or `I` (main screen) to flip the colour inversion, or `c` to swap red and blue on the ST7796.
4. Then it switches to a live view: each small screen shows its fader as a bar, and the main screen shows the encoder, the button-board interrupt line and the four fader readings. Move each fader end to end (about 0 to 4095), and turn and press the encoder.
5. Motor test, with 12 V connected: type `m` (or click the encoder). Each fader nudges, runs to both ends and stops in the middle. The report says if a motor didn't move, has short travel, or is wired reversed (reversed is fine: the firmware learns it). `1`–`4` tests one fader.

Type `h` for all the commands. Holding the encoder shows the colour pattern again.

The test runs from the ESP32's own USB, so a board with no 5 V regulator fitted can still be checked. The motors need the 12 V supply, and the LED strip needs the board's 5 V regulator.

## Main screen (3.2" or 3.5")

Two main screens are supported. Both are SPI modules with a 14-pin header, and both use the same wiring:

| Screen | Size | Driver | Colours setting |
|---|---|---|---|
| 3.2" (e.g. LCDWiki MSP3218 / MSP3222) | 240×320 | ILI9341 | TN: normal, IPS: inverted |
| 3.5" (e.g. LCDWiki MSP3525) | 320×480 | ST7796 | usually inverted |

Only the first 8 pins are used. Wire them to the main-screen socket S5:

| S5 | Screen pin |
|---|---|
| GND | 2 GND |
| 3V3 | 1 VCC |
| SCK | 7 SCK |
| MOSI | 6 SDI (MOSI) |
| RES | 4 RESET |
| DC | 5 DC/RS |
| CS | 3 CS |
| BLK | 8 LED |

Leave pin 9 (SDO/MISO) and the touch / SD pins unconnected. Clip the header pins short and solder the wires to the stubs, because there isn't room for the header under the lid. The board also sits over the S5 and J5 sockets: don't fit those two sockets, and solder the wires straight into their holes.

If the backlight comes on but the screen stays white, the picture data isn't getting through: check the wires (a loose push-on jumper is the usual cause). The hardware test's `p` command checks each wire with a meter.

Choosing the screen:
- **Menu** (hold the encoder) → **Main screen: 3.2" / 3.5"** switches type and restarts. It also sets the usual colour setting for that screen.
- **Setup page** → **Main screen**.
- If the main screen stays blank because the wrong type is selected: **hold the knob while powering on**. That switches type, and the fader screens show which one it's now set to.

Also in the menu:
- **Turn screen upside down** flips the main screen if it's mounted the other way round.
- **Screen colours** inverts the colours if they look like a negative.

## Setup

1. On first start (no Wi-Fi saved) the console makes a Wi-Fi network called **Fader Console Setup**. Join it on your phone and the setup page opens. If it doesn't, go to `http://192.168.4.1`.
2. Enter:
   - your Wi-Fi details;
   - for smart home mode: the **Home Assistant address**, e.g. `http://homeassistant.local:8123`, and a **long-lived access token** (Home Assistant → your profile → Security → Long-lived access tokens).
3. Later, the same page is at **http://fader-console.local**.

## Using it

| Control | PC volume mode | Smart home mode |
|---|---|---|
| Faders | volume of the app on that fader | brightness of that light |
| Turn the encoder | master volume (the PC app can switch this to paging) | next / previous area |
| **Press and turn** the encoder | next / previous page of apps | next / previous area |
| Click the encoder | sent to the PC app (default: mute master) | whole area on / off |
| **Hold** the encoder (without turning) | menu (both modes) | menu (both modes) |
| Buttons 1–4 | mute that fader's app (PC app decides) | toggle that fader's light |

The menu has:
- switch mode
- Bluetooth on / off
- pair a new PC
- check for updates
- Wi-Fi setup
- screen brightness
- recalibrate faders
- about

At power-on the faders run to both ends once to learn their range and direction, so keep your hands off for about 3 seconds. Without the 12 V supply the faders still work by hand; the motors start working once 12 V is plugged in.

## Releases and over-the-air updates

Releases come from the `VERSION` file at the top of the repo (see the main README). Each release includes:
- `fader-console-esp32s3.bin`: the one the console downloads;
- `fader-console-esp32s3-full.bin`: for flashing by USB.

Consoles check for a new release 30 s after joining Wi-Fi and then every 6 hours. If automatic updates are on, they install it once nobody has touched the console for 2 minutes. You can also update from **Menu → Check for updates**. Downloads use HTTPS with certificate checking.

Builds from the Arduino IDE report a `-dev` version. They never update by themselves, so a test build isn't replaced two minutes after flashing it, but **Check for updates** still installs the latest release.

## Building from the command line

```
arduino-cli compile --fqbn "esp32:esp32:esp32s3:FlashSize=16M,PSRAM=opi,FlashMode=qio,PartitionScheme=custom,USBMode=hwcdc,CDCOnBoot=cdc" firmware/FaderConsole
```
