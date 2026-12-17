/*
  Fader Console firmware - ESP32-S3-DevKitC-1 (N16R8) on the Fader Console PCB v1.4

  Two modes, switched from the menu (hold the encoder knob):
    PC volume   - VolumeMode.cpp     (talks to the PC app over USB or Bluetooth)
    Smart home  - SmartHomeMode.cpp  (talks to Home Assistant over Wi-Fi)
  Both stay connected in the background, so switching is instant.

  Arduino IDE settings (Tools menu):
    Board: "ESP32S3 Dev Module"     Flash Size: 16MB     PSRAM: "OPI PSRAM"
    Partition Scheme: "Custom" (uses partitions.csv in this folder)
    USB Mode: "Hardware CDC and JTAG"     USB CDC On Boot: "Enabled"
  Libraries: see firmware/README.md
*/
#include "Config.h"
#include "Settings.h"
#include "I2CBus.h"
#include "MotorFaders.h"
#include "Screens.h"
#include "Ui.h"
#include "Icons.h"
#include "Inputs.h"
#include "Leds.h"
#include "PcLink.h"
#include "PcSettings.h"
#include "Net.h"
#include "OtaUpdate.h"
#include "FwUpdate.h"
#include "HomeAssistant.h"
#include "VolumeMode.h"
#include "SmartHomeMode.h"

static Mode *const modes[2] = {&volumeMode, &smartHomeMode};
static Mode *cur = nullptr;
static bool started = false;

Ui::Status consoleStatus() {
  Ui::Status s;
  s.usb = PcLink::usbActive();
  s.ble = PcLink::bleConnected();
  s.wifi = Net::wifiConnected();
  s.ha = ha.online();
  s.motors = MotorFaders::motorsPowered();
  return s;
}

static void switchMode(ConsoleMode m) {
  Mode *next = modes[(int)m];
  if (next == cur) return;
  if (cur) { cur->leave(); cur->active = false; }
  cur = next;
  cur->active = true;
  settings.mode = m;
  settings.save();
  PcLink::send(String("MODE ") + (m == ConsoleMode::PcVolume ? "pc" : "home"));
  cur->enter();
}

// ------------------------------- menu (hold the encoder knob) ------------------------------
enum class View : uint8_t { Closed, List, Brightness, Info };
static View view = View::Closed;
static int sel = 0;
static uint32_t menuTouched = 0;
static String infoTitle, infoBody;

enum Item { I_MODE, I_BLE, I_PAIR, I_UPDATE, I_SETUP, I_BRIGHT, I_SCREEN, I_FLIP, I_INVERT, I_CAL, I_ABOUT, I_CLOSE, I_COUNT };

static void showList() {
  String items[I_COUNT];
  items[I_MODE] = settings.mode == ConsoleMode::PcVolume ? "Mode: PC volume" : "Mode: Smart home";
  items[I_BLE] = settings.bleEnabled ? "Bluetooth: on" : "Bluetooth: off";
  items[I_PAIR] = "Pair a new PC (Bluetooth)";
  items[I_UPDATE] = "Check for updates";
  items[I_SETUP] = "Wi-Fi & Home Assistant";
  items[I_BRIGHT] = "Screen brightness";
  items[I_SCREEN] = String("Main screen: ") + Screens::mainName(settings.mainScreen);
  items[I_FLIP] = "Turn screen upside down";
  items[I_INVERT] = settings.mainInvert ? "Screen colours: inverted" : "Screen colours: normal";
  items[I_CAL] = "Recalibrate faders";
  items[I_ABOUT] = "About";
  items[I_CLOSE] = "Close";
  Ui::drawMenu("Menu", items, I_COUNT, sel);
}

static void showInfo(const String &t, const String &b) {
  view = View::Info;
  infoTitle = t;
  infoBody = b;
  Ui::drawMessage(t, b);
}

static void openMenu() {
  view = View::List;
  sel = 0;
  menuTouched = millis();
  Ui::lockMain(true);
  showList();
}

static void closeMenu() {
  view = View::Closed;
  Ui::lockMain(false);
  if (cur) cur->redraw();
}

static void menuSelect() {
  switch (sel) {
    case I_MODE:
      switchMode(settings.mode == ConsoleMode::PcVolume ? ConsoleMode::SmartHome : ConsoleMode::PcVolume);
      closeMenu();
      return;
    case I_BLE:
      PcLink::setBleEnabled(!settings.bleEnabled);
      showList();
      return;
    case I_PAIR:
      PcLink::startBlePairing();
      showInfo("Pairing", "Click Connect in the PC app now.\nThe next PC to connect\nbecomes this console's PC.");
      return;
    case I_UPDATE: {
      Ui::drawMessage("Updates", "Checking GitHub...");
      Screens::pushNow(Screens::MAIN);
      bool has = OtaUpdate::checkNow(true);          // installs (and restarts) if there's a newer one
      showInfo("Updates", has ? OtaUpdate::status() : OtaUpdate::status() + "\nRunning " FW_VERSION);
      return;
    }
    case I_SETUP:
      if (Net::setupNetworkActive())
        showInfo("Setup", "On your phone, join Wi-Fi\n\"" + Net::setupNetworkName() + "\"\nthen open http://192.168.4.1");
      else
        showInfo("Setup", "On your phone or PC open\nhttp://fader-console.local\nor http://" + Net::ip());
      return;
    case I_BRIGHT:
      view = View::Brightness;
      Ui::drawMessage("Brightness", "Turn to adjust, click when done", settings.backlight * 100 / 255);
      return;
    case I_SCREEN: {
      // the other screen type needs a different driver and canvas size, so restart into it
      uint8_t next = settings.mainScreen == 1 ? 0 : 1;
      Ui::drawMessage("Main screen", String("Switching to ") + Screens::mainName(next) +
                                         "\nRestarting...\nBlank? Hold the knob\nwhile powering on");
      Screens::pushNow(Screens::MAIN);
      settings.mainScreen = next;
      settings.mainInvert = next == 1;               // 3.5" IPS screens usually need inverting, 3.2" TN ones don't
      settings.save();
      delay(2500);
      ESP.restart();
      return;
    }
    case I_FLIP:
    case I_INVERT:
      if (sel == I_FLIP) settings.mainFlip = !settings.mainFlip;
      else settings.mainInvert = !settings.mainInvert;       // IPS screens usually need this on
      settings.save();
      Screens::applyMainOptions();
      showList();
      return;
    case I_CAL:
      MotorFaders::recalibrate();
      closeMenu();
      started = false;                                // re-enter the mode once calibration ends
      return;
    case I_ABOUT:
      showInfo("Fader Console", String("Firmware ") + FW_VERSION + "\n" + (Net::wifiConnected() ? "IP " + Net::ip() : String("No Wi-Fi")) +
                                    "\n" + OtaUpdate::status());
      return;
    default:
      closeMenu();
      return;
  }
}

static void menuInput(Inputs::Event ev) {
  menuTouched = millis();
  if (ev.type == Inputs::EvType::PressTurn) ev.type = Inputs::EvType::Turn;   // the menu doesn't care
  if (ev.type == Inputs::EvType::LongPress) { closeMenu(); return; }
  switch (view) {
    case View::List:
      if (ev.type == Inputs::EvType::Turn) { sel = constrain(sel + ev.value, 0, I_COUNT - 1); showList(); }
      else if (ev.type == Inputs::EvType::Click) menuSelect();
      break;
    case View::Brightness:
      if (ev.type == Inputs::EvType::Turn) {
        settings.backlight = constrain((int)settings.backlight + ev.value * 10, 10, 255);
        Screens::setBacklight(settings.backlight);
        Ui::drawMessage("Brightness", "Turn to adjust, click when done", settings.backlight * 100 / 255);
      } else if (ev.type == Inputs::EvType::Click) { settings.save(); view = View::List; showList(); }
      break;
    case View::Info:
      if (ev.type == Inputs::EvType::Click || ev.type == Inputs::EvType::Turn) { view = View::List; showList(); }
      break;
    default: break;
  }
}

static void handleInput(const Inputs::Event &ev) {
  if (view != View::Closed) { menuInput(ev); return; }
  if (!cur || !started) return;
  switch (ev.type) {
    case Inputs::EvType::LongPress: openMenu(); break;
    case Inputs::EvType::Turn: cur->onTurn(ev.value); break;
    case Inputs::EvType::PressTurn: cur->onPressTurn(ev.value); break;
    case Inputs::EvType::Click: cur->onClick(); break;
    case Inputs::EvType::ButtonDown: cur->onButton(ev.value, true); break;
    case Inputs::EvType::ButtonUp: cur->onButton(ev.value, false); break;
    default: break;
  }
}

// ------------------------------- setup / loop ----------------------------------------------
void setup() {
  settings.load();

  // Holding the knob while powering on switches the main screen type (3.2" <-> 3.5"), for when the
  // wrong one is selected and the main screen stays blank. The fader screens confirm it.
  pinMode(PIN_ENC_SW, INPUT_PULLUP);
  delay(5);
  bool switchScreen = digitalRead(PIN_ENC_SW) == LOW;
  if (switchScreen) {
    settings.mainScreen = settings.mainScreen == 1 ? 0 : 1;
    settings.mainInvert = settings.mainScreen == 1;
    settings.save();
  }

  I2CBus::begin();
  MotorFaders::begin();          // also owns the screens' reset line, so it goes first
  MotorFaders::setReverse(settings.faderReverse);
  Screens::begin();
  if (switchScreen) {
    for (int i = 0; i < NUM_FADERS; i++) {
      Ui::drawSmallMessage(i, "Main screen", Screens::mainName(settings.mainScreen));
      Screens::pushNow(i);
    }
    uint32_t t0 = millis();
    while (digitalRead(PIN_ENC_SW) == LOW && millis() - t0 < 10000) delay(10);   // let go of the knob first
    delay(1500);
  }
  Ui::drawMessage("Fader Console", String("Firmware ") + FW_VERSION + "\nHands off the faders\nfor a few seconds");
  Screens::pushNow(Screens::MAIN);
  Icons::begin();
  Inputs::begin();
  Leds::begin();
  PcLink::begin();
  Net::begin();
  volumeMode.begin();
  smartHomeMode.begin();
  cur = modes[settings.mode == ConsoleMode::SmartHome ? 1 : 0];
  cur->active = true;
}

void loop() {
  PcLink::poll();
  String line;
  while (PcLink::nextLine(line))
    if (!FwUpdate::handle(line) && !PcSettings::handle(line)) volumeMode.onPcLine(line);
  FwUpdate::loop();

  Inputs::poll();
  Inputs::Event ev;
  while (Inputs::next(ev)) handleInput(ev);

  MotorFaders::HandMove hm;
  while (MotorFaders::pollHandMove(hm)) if (started) cur->onHandMove(hm.idx, hm.pct);

  if (!started && !MotorFaders::calibrating()) { started = true; cur->enter(); }

  volumeMode.loop();
  smartHomeMode.loop();
  Net::loop();
  if (!FwUpdate::busy())                       // not while the PC sends one
    OtaUpdate::loop(started && view == View::Closed && volumeMode.idle() && smartHomeMode.idle());

  if (view != View::Closed && millis() - menuTouched > 30000) closeMenu();
  Leds::show();
  Screens::flush();
  PcLink::poll();                               // drawing takes a while: keep the USB buffer drained
  PcSettings::loop();
}
