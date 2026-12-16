// Minimal driver for the 3.5" ST7796 main screen (320x480, e.g. LCDWiki MSP3525).
// Built on Adafruit_SPITFT, so all the usual Adafruit GFX drawing calls work.
#pragma once
#include <Adafruit_SPITFT.h>

class ST7796 : public Adafruit_SPITFT {
 public:
  bool bgr = true;   // colour order: swap if red and blue come out the wrong way round

  ST7796(SPIClass *spi, int8_t cs, int8_t dc) : Adafruit_SPITFT(320, 480, spi, cs, dc, -1) {}

  void begin(uint32_t freq = 40000000) override {
    initSPI(freq, SPI_MODE0);
    invertOnCommand = 0x21;
    invertOffCommand = 0x20;

    static const uint8_t unlock1[] = {0xC3}, unlock2[] = {0x96};
    static const uint8_t lock1[] = {0x3C}, lock2[] = {0x69};
    static const uint8_t colmod[] = {0x55};                 // 16-bit colour
    static const uint8_t inv[] = {0x01};                    // 1-dot inversion
    static const uint8_t dfc[] = {0x80, 0x02, 0x3B};
    static const uint8_t doca[] = {0x40, 0x8A, 0x00, 0x00, 0x29, 0x19, 0xA5, 0x33};
    static const uint8_t pwr2[] = {0x06}, pwr3[] = {0xA7}, vcom[] = {0x18};
    static const uint8_t gamP[] = {0xF0, 0x09, 0x0B, 0x06, 0x04, 0x15, 0x2F, 0x54, 0x42, 0x3C, 0x17, 0x14, 0x18, 0x1B};
    static const uint8_t gamN[] = {0xE0, 0x09, 0x0B, 0x06, 0x04, 0x03, 0x2B, 0x43, 0x42, 0x3B, 0x16, 0x14, 0x17, 0x1B};

    sendCommand(0x01);  delay(150);       // software reset
    sendCommand(0x11);  delay(150);       // sleep out
    sendCommand(0xF0, unlock1, 1);
    sendCommand(0xF0, unlock2, 1);
    sendCommand(0x3A, colmod, 1);
    sendCommand(0xB4, inv, 1);
    sendCommand(0xB6, dfc, sizeof dfc);
    sendCommand(0xE8, doca, sizeof doca);
    sendCommand(0xC1, pwr2, 1);
    sendCommand(0xC2, pwr3, 1);
    sendCommand(0xC5, vcom, 1);  delay(120);
    sendCommand(0xE0, gamP, sizeof gamP);
    sendCommand(0xE1, gamN, sizeof gamN);  delay(120);
    sendCommand(0xF0, lock1, 1);
    sendCommand(0xF0, lock2, 1);  delay(120);
    sendCommand(0x29);                    // display on
    setRotation(0);
  }

  // 0 / 2 = portrait (320 x 480), 1 / 3 = landscape (480 x 320)
  void setRotation(uint8_t r) override {
    rotation = r & 3;
    uint8_t m;
    switch (rotation) {
      case 0:  m = 0x40; _width = WIDTH;  _height = HEIGHT; break;   // MX
      case 1:  m = 0x20; _width = HEIGHT; _height = WIDTH;  break;   // MV
      case 2:  m = 0x80; _width = WIDTH;  _height = HEIGHT; break;   // MY
      default: m = 0xE0; _width = HEIGHT; _height = WIDTH;  break;   // MX MY MV
    }
    if (bgr) m |= 0x08;
    sendCommand(0x36, &m, 1);
  }

  void setAddrWindow(uint16_t x, uint16_t y, uint16_t w, uint16_t h) override {
    uint32_t xa = ((uint32_t)x << 16) | (x + w - 1);
    uint32_t ya = ((uint32_t)y << 16) | (y + h - 1);
    writeCommand(0x2A);  SPI_WRITE32(xa);
    writeCommand(0x2B);  SPI_WRITE32(ya);
    writeCommand(0x2C);
  }
};
