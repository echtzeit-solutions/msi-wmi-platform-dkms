# i915: don't expose GMBUS pins nothing uses

A userspace EDID probe on an `i915 gmbus *` i2c adapter (KDE powerdevil's libddcutil does
one at login) blocks S0ix on the MS-16V5 until the next reboot. The firmware sets the DDC
pads of those pins to GPIO mode, the GMBUS transfer never completes, and GMBUS2 stays
ACTIVE. The PMC then reports `PCH_UNIT_NOT_IDLE` and SLP_S0 is never asserted. Nothing
in GMBUS resets it (SW_CLR_INT, STOP cycles on any pin).

- `0001`: ADL-P gets its own GMBUS pin table (dpa, dpb, tc1-4), matching `adlp_ddc_pin_map`.
  The ICP table it used also registered dpc, tc5 and tc6.
- `0002`: on ICP+ PCHs, unregister GMBUS adapters no connector uses as DDC bus.

Found with `suspend/reboot-loop/s0ix-cycles` (`-a regs,ddc=N:M,regs`); see bead 0d6.

Test on the 7.3 build (`~/src-laptop/linux-upstream`, branch `gmbus-unused`):

```bash
make KERNELRELEASE=7.3.0-rc6-s0ix-s0ix modules_prepare     # in linux-upstream
make -j$(nproc) KERNELRELEASE=7.3.0-rc6-s0ix-s0ix M=drivers/gpu/drm/i915 modules
sudo ./install.sh                                    # updates/i915.ko + initramfs
sudo ./install.sh remove                             # back to the stock module
```
