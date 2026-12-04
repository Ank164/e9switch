# Protocol tools

Used to work out the E9 Pro's USB protocol. Not needed to build or run E9Switch.

- `hidlog/`: a logging `hid.dll` proxy. Build it for 32-bit
  (`cargo build --release --target i686-pc-windows-msvc`) and drop it next to
  a *copy* of the vendor app's `GamingMS.exe` (the vendor app is 32-bit, so
  the DLL must be too). Every feature report the app sends or reads is
  appended to `%TEMP%\e9_hid_log.txt`.
- `ghidra/`: headless Ghidra scripts. `DumpHid.java` decompiles everything
  that calls `HidD_SetFeature`/`HidD_GetFeature` (3 levels up);
  `FindOffsets.java` decompiles functions that use given struct offsets.

  ```
  analyzeHeadless <proj_dir> e9 -import GamingMS.exe -postScript DumpHid.java out.c
  ```

Decompiled vendor code and captured logs aren't committed.
