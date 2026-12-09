// Fader Console - board pins and fixed settings (PCB v1.4, ESP32-S3-DevKitC-1 N16R8)
#pragma once
#include <Arduino.h>

#ifndef FW_VERSION
#define FW_VERSION "0.0.0-dev"           // set by the GitHub build from the VERSION file
#endif
#define DEFAULT_UPDATE_REPO "Blake-McCullough/fader-console"
#define FW_ASSET_NAME "fader-console-esp32s3.bin"
#define DEVICE_NAME "Fader Console"

constexpr int NUM_FADERS = 4;

// ---- motor faders ---------------------------------------------------------
constexpr uint8_t PIN_WIPER[NUM_FADERS] = {4, 5, 6, 7};      // ADC1 (safe with Wi-Fi on)
constexpr uint8_t PIN_PWM[NUM_FADERS]   = {15, 16, 17, 18};  // TB6612 PWMA/PWMB
// direction pins live on the MCP23017 @0x20: GPA0..7 = F1 IN1,IN2, F2 IN1,IN2, F3 IN1,IN2, F4 IN1,IN2
constexpr uint8_t MCP_MAIN_ADDR = 0x20;
constexpr uint8_t MCPB_STBY    = 0;      // GPB0: TB6612 standby (both drivers)
constexpr uint8_t MCPB_LCD_RES = 1;      // GPB1: reset line of all screens

// ---- encoder ----------------------------------------------------------------
constexpr uint8_t PIN_ENC_A = 8, PIN_ENC_B = 9, PIN_ENC_SW = 10;

// ---- screens (shared SPI) ---------------------------------------------------
constexpr uint8_t PIN_SPI_SCK = 12, PIN_SPI_MOSI = 11;
constexpr uint8_t PIN_LCD_DC = 13, PIN_LCD_BLK = 14;
constexpr uint8_t PIN_CS_FADER[NUM_FADERS] = {1, 2, 42, 41};
constexpr uint8_t PIN_CS_MAIN = 40;

// ---- I2C (MCP23017s, button board, expansion) ------------------------------
constexpr uint8_t PIN_SDA = 47, PIN_SCL = 21;
constexpr uint8_t PIN_BTN_INT = 39;      // open-drain INT from button board / expansion (active low)

// ---- RGB LED strip (WS2812, through 74HCT125) ------------------------------
constexpr uint8_t PIN_LED_DATA = 3;

// ---- small helpers ------------------------------------------------------------
enum class ConsoleMode : uint8_t { PcVolume = 0, SmartHome = 1 };
