// Shared I2C bus (motor direction chip, button board, expansion) with a lock,
// because the fader task and the main loop both use it.
#pragma once
#include <Arduino.h>
#include <Wire.h>

namespace I2CBus {
void begin();
void lock();
void unlock();
bool writeReg(uint8_t addr, uint8_t reg, uint8_t value);
bool writeReg16(uint8_t addr, uint8_t reg, uint16_t value);   // reg, reg+1 (A then B)
bool readReg16(uint8_t addr, uint8_t reg, uint16_t &value);
bool present(uint8_t addr);
}

// Minimal MCP23017 (IOCON.BANK = 0 register map)
namespace Mcp {
constexpr uint8_t IODIRA = 0x00, IPOLA = 0x02, GPINTENA = 0x04, DEFVALA = 0x06, INTCONA = 0x08, IOCON = 0x0A,
                  GPPUA = 0x0C, INTFA = 0x0E, INTCAPA = 0x10, GPIOA = 0x12, OLATA = 0x14;
}
