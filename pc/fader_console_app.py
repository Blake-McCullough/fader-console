"""Entry point for running from a checkout (and for PyInstaller): python fader_console_app.py"""
import sys

from fader_console.__main__ import main

if __name__ == "__main__":
    sys.exit(main())
