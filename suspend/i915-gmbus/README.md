# i915: don't expose GMBUS pins nothing uses

## Applies to

Intel graphics with an ICP or later PCH (Ice Lake and newer laptops; patch 0001 is specific to
Alder Lake-P), when the board wires no HDMI connector to some or all GMBUS pins. Found on the
MS-16V5 (Alder Lake-P, no HDMI on the iGPU).

How to tell if you're affected:

```bash
grep -H . /sys/bus/i2c/devices/*/name | grep 'i915 gmbus'   # adapters exposed for unused pins
sudo cat /sys/kernel/debug/pmc_core/slp_s0_residency_usec   # stays 0 across a suspend...
# ...and ../pmc-blockers reports BTC_POWER_MANAGEMENT_PCH_UNIT_NOT_IDLE for most of the suspend
```

## The problem

A userspace EDID probe on an `i915 gmbus *` i2c adapter (KDE PowerDevil's libddcutil does one at
login when the i2c-dev nodes are user accessible) blocks S0ix until the next reboot. The firmware
sets the DDC pads of those pins to GPIO mode, the GMBUS transfer never completes, and GMBUS2
stays ACTIVE. The PMC then reports `PCH_UNIT_NOT_IDLE` and SLP_S0 is never asserted. Nothing in
GMBUS resets it (SW_CLR_INT, STOP cycles on any pin). Measured on the MS-16V5: before the probe
S0ix in 12/12 suspend cycles, after it 0/9.

- `0001`: ADL-P gets its own GMBUS pin table (dpa, dpb, tc1-4), matching `adlp_ddc_pin_map`.
  The ICP table it used also registered dpc, tc5 and tc6.
- `0002`: on ICP+ PCHs, unregister GMBUS adapters no connector uses as its DDC bus.

The two `000x-*.patch` files apply to mainline (developed on 7.3-rc). They have not been sent
upstream yet.

## Ubuntu 7.0 kernels: DKMS

`dkms/` builds i915 from Ubuntu's `linux-source-7.0.0` tarball with `dkms/patches/7.0.0/` (the
same two changes, using 7.0's older `GMBUS_PIN_*_BXT`/`GPIOB` names) and installs it to
`updates/dkms`. It only works for Ubuntu `7.0.0-*-generic` kernels; the installer checks that
first. `build.sh` refuses to build when the linux-source package and the kernel have different
ABI numbers (e.g. kernel `-39` while linux-source is still `-38`); DKMS then keeps the stock
i915. After a kernel update, update `linux-source-7.0.0` too.

```bash
sudo apt install linux-source-7.0.0
sudo ./install-dkms.sh                  # newest installed 7.0.0-*-generic, + initramfs
sudo ./install-dkms.sh 7.0.0-38-generic # a specific kernel
```

Check after the reboot: `modinfo -n i915` points to `updates/dkms`, and the only `i915 gmbus`
adapters left in `/sys/bus/i2c/devices/*/name` are those an HDMI connector uses (none on the
MS-16V5).

### Uninstall

```bash
sudo ./install-dkms.sh --uninstall      # stock i915 from the next boot
```

## Other distros / your own kernel

The DKMS package depends on Ubuntu's linux-source tarball. Elsewhere, patch your kernel tree and
rebuild i915:

```bash
cd /path/to/your/kernel/source          # the exact source of the kernel you run
git am /path/to/suspend/i915-gmbus/000[12]-*.patch   # mainline (7.3-rc); for 7.0 and older see below
```

- **Full kernel build** (distro source package or your own tree): rebuild and install the kernel
  as you normally do (e.g. Fedora `rpmbuild` with the patches added to the spec, Arch a PKGBUILD
  with the patches in `source=`, or `make && sudo make modules_install install`).
- **Module only**, against the configured tree of the running kernel (its `.config` and
  `Module.symvers` must match, and `KERNELRELEASE` must equal `uname -r`):

  ```bash
  make modules_prepare
  make -j"$(nproc)" M=drivers/gpu/drm/i915 modules
  sudo install -Dm644 drivers/gpu/drm/i915/i915.ko /lib/modules/$(uname -r)/updates/i915.ko
  sudo depmod -a
  # rebuild the initramfs (update-initramfs -u, dracut -f or mkinitcpio -P): i915 is in it
  ```

  With Secure Boot, sign the module with your enrolled key first. Undo by deleting
  `updates/i915.ko`, `depmod -a` and rebuilding the initramfs.

The `000x-*.patch` files target current mainline (developed on 7.3-rc), where the GMBUS pins
were renamed after 7.0. For 7.0 and older trees (which use `GMBUS_PIN_*_BXT` and `GPIOB`), apply
`dkms/patches/7.0.0/gmbus-unused.patch` instead (`patch -p1`): the same two changes in one file.
It may need small adjustments on older 6.x trees; only 7.0 was tested.

A workaround without a kernel rebuild is to keep userspace off those buses: don't give users
access to `/dev/i2c-*` for the `i915 gmbus` adapters, or stop libddcutil from probing them. It
does not stop other probes, and it is easy to undo by accident.
