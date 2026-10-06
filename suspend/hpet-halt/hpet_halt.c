// SPDX-License-Identifier: GPL-2.0-only
/*
 * hpet_halt - stop an HPET main counter that firmware left running but the
 * kernel does not use.
 *
 * On Alder Lake (and other PC10-capable Intel parts) the kernel force-disables
 * the HPET ("HPET dysfunctional in PC10. Force disabled.") but never stops the
 * counter. Firmware (EDK2-style HpetTimerDxe) leaves ENABLE_CNF set at
 * ExitBootServices, so the counter keeps running and the PCH timer block (ITSS)
 * keeps requesting its clock, which blocks S0ix (PMC LPM requirement
 * ITSS_CLK_SRC_REQ). Clear ENABLE_CNF at load and again around every system
 * sleep transition.
 *
 * Does nothing if the kernel uses the HPET (is_hpet_enabled()).
 */

#define pr_fmt(fmt) KBUILD_MODNAME ": " fmt

#include <linux/acpi.h>
#include <linux/bits.h>
#include <linux/io.h>
#include <linux/module.h>
#include <linux/suspend.h>
#include <asm/hpet.h>

#define HPET_MMIO_LEN		0x400
#define HPET_CAP_ID		0x00
#define HPET_GEN_CFG		0x10
#define HPET_CFG_ENABLE_CNF	BIT(0)

static void __iomem *hpet_base;
static u64 hpet_phys;

static void hpet_halt_counter(const char *why)
{
	u32 cfg;

	cfg = readl(hpet_base + HPET_GEN_CFG);
	if (!(cfg & HPET_CFG_ENABLE_CNF))
		return;

	writel(cfg & ~HPET_CFG_ENABLE_CNF, hpet_base + HPET_GEN_CFG);
	pr_info("HPET at %#llx stopped (%s, cfg %#x -> %#x)\n", hpet_phys, why,
		cfg, readl(hpet_base + HPET_GEN_CFG));
}

static int hpet_halt_pm_notify(struct notifier_block *nb, unsigned long action,
			       void *data)
{
	switch (action) {
	case PM_SUSPEND_PREPARE:
	case PM_HIBERNATION_PREPARE:
		hpet_halt_counter("suspend");
		break;
	case PM_POST_SUSPEND:
	case PM_POST_HIBERNATION:
	case PM_POST_RESTORE:
		/* firmware resume (S3, hibernate restore) may restart it */
		hpet_halt_counter("resume");
		break;
	}

	return NOTIFY_DONE;
}

static struct notifier_block hpet_halt_pm_nb = {
	.notifier_call = hpet_halt_pm_notify,
};

static int __init hpet_halt_init(void)
{
	struct acpi_table_hpet *tbl;
	acpi_status status;
	int ret;

	if (is_hpet_enabled()) {
		pr_info("kernel uses the HPET, nothing to do\n");
		return -ENODEV;
	}

	status = acpi_get_table(ACPI_SIG_HPET, 0, (struct acpi_table_header **)&tbl);
	if (ACPI_FAILURE(status))
		return -ENODEV;
	hpet_phys = tbl->address.address;
	acpi_put_table((struct acpi_table_header *)tbl);
	if (!hpet_phys)
		return -ENODEV;

	hpet_base = ioremap(hpet_phys, HPET_MMIO_LEN);
	if (!hpet_base)
		return -ENOMEM;

	/* all-ones: HPET decode disabled or not present */
	if (readl(hpet_base + HPET_CAP_ID) == ~0U) {
		ret = -ENODEV;
		goto err_unmap;
	}

	ret = register_pm_notifier(&hpet_halt_pm_nb);
	if (ret)
		goto err_unmap;

	hpet_halt_counter("load");
	return 0;

err_unmap:
	iounmap(hpet_base);
	return ret;
}

static void __exit hpet_halt_exit(void)
{
	unregister_pm_notifier(&hpet_halt_pm_nb);
	iounmap(hpet_base);
}

module_init(hpet_halt_init);
module_exit(hpet_halt_exit);

MODULE_DESCRIPTION("Stop the firmware-started HPET counter when the kernel does not use it (S0ix)");
MODULE_LICENSE("GPL");
