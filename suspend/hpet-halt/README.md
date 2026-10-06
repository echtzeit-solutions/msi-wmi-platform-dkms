# hpet_halt: stop the firmware-started HPET (S0ix blocker)

Firmware (EDK2-style `HpetTimerDxe`, the BIOS's only UEFI timer driver) starts the HPET
main counter and never stops it at ExitBootServices. On Alder Lake the kernel then
force-disables the HPET ("HPET dysfunctional in PC10. Force disabled."), but that only
stops the kernel from *using* it. The counter keeps running, so the PCH timer block (ITSS)
keeps requesting its clock. The PMC reports `ITSS_CLK_SRC_REQ` (LPM vnn_misc bit 19) as an
unmet S0ix requirement, and SLP_S0 can never assert.

This module clears HPET `ENABLE_CNF` at load and again on every suspend/hibernate
transition (PM notifier), but only when the kernel isn't using the HPET
(`is_hpet_enabled()` is false). It refuses to load otherwise.

Verified on MS-16V5 (BIOS E16V5IMS.10F, kernel 7.0): the counter stops, and
`ITSS_CLK_SRC_REQ` is met during s2idle. Note that this alone does **not** make the machine
reach S0ix. Three PMC-internal requirements are still unmet (see bead
`linux-msi-ms16v5-0d6`).

Don't flip the hidden BIOS option "High Precision Timer" (PchSetup 0x1F) instead.
HpetTimerDxe is the firmware's only timer driver, so disabling the HPET there risks a
firmware boot hang.

## Install
```bash
sudo ./install.sh        # DKMS build/install + /etc/modules-load.d/hpet-halt.conf
dmesg | grep hpet_halt   # "HPET at 0xfed00000 stopped (load, cfg 0x1 -> 0x0)"
```

## Remove
```bash
sudo rm /etc/modules-load.d/hpet-halt.conf
sudo dkms remove hpet-halt-dkms/0.1 --all && sudo rmmod hpet_halt
```

Upstream, the proper fix is to stop the counter in the kernel's PC10 force-disable path
(`arch/x86/kernel/hpet.c`, `hpet_is_pc10_damaged()`).
