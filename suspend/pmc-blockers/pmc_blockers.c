// SPDX-License-Identifier: GPL-2.0-only
/*
 * pmc_blockers - expose the Alder Lake-P PMC S0ix blocker counters.
 *
 * The PMC keeps per-condition "blocking time" counters (BTC_*: time a
 * condition prevented SLP_S0 while the package was in C10, 10 ms ticks) and
 * energy-reporting activity counters (PMC_*: 1 us ticks) in the PMC Shared
 * SRAM, PCI 00:14.2 BAR0. Windows' Intel PEP driver snapshots them around
 * DRIPS to name the blockers in its sleep study; intel_pmc_core does not
 * expose them on ADL. The BAR has memory decode disabled after boot.
 *
 * debugfs (pmc_blockers/):
 *   counters      current raw value of every named counter
 *   last_suspend  per-counter delta across the last system suspend
 *                 ('*' = counter intelpep reports as a blocker)
 *
 * The PMC_* counters only count once energy reporting is enabled
 * (PWRM+0x1048 bit 1, as intelpep does); enable_er=1 sets that bit.
 */

#define pr_fmt(fmt) KBUILD_MODNAME ": " fmt

#include <linux/debugfs.h>
#include <linux/io.h>
#include <linux/module.h>
#include <linux/pci.h>
#include <linux/seq_file.h>
#include <linux/suspend.h>
#include <asm/cpu_device_id.h>
#include <asm/intel-family.h>

#include "adlp_counters.h"

#define SSRAM_DEVFN		PCI_DEVFN(0x14, 2)
#define SSRAM_DID		0x51ef
#define SSRAM_LEN		0x4000

#define PWRM_BASE		0xfe000000
#define PWRM_LEN		0x2000
#define PWRM_ER_CAP		0x1818	/* bit 2: energy reporting supported */
#define PWRM_ER_CTL		0x1048	/* bit 1: energy reporting enable */

#define BTC_TICKS_PER_SEC	100
#define ER_TICKS_PER_SEC	1000000

static bool enable_er;
module_param(enable_er, bool, 0444);
MODULE_PARM_DESC(enable_er, "Enable PMC energy-reporting counters (writes PWRM+0x1048 bit 1)");

#define NBTC	ARRAY_SIZE(adlp_btc_ctrs)
#define NER	ARRAY_SIZE(adlp_er_ctrs)

static struct pci_dev *ssram_pdev;
static void __iomem *ssram;
static u16 ssram_cmd_saved;
static struct dentry *dbg_dir;

static DEFINE_MUTEX(snap_lock);
static u32 pre_btc[NBTC], pre_er[NER];
static u32 delta_btc[NBTC], delta_er[NER];
static bool have_pre, have_delta;

static void snapshot(u32 *btc, u32 *er)
{
	unsigned int i;

	for (i = 0; i < NBTC; i++)
		btc[i] = readl(ssram + adlp_btc_ctrs[i].off);
	for (i = 0; i < NER; i++)
		er[i] = readl(ssram + adlp_er_ctrs[i].off);
}

static void show_ctr(struct seq_file *s, const struct pmc_ctr *c, u32 val,
		     unsigned int ticks_per_sec)
{
	seq_printf(s, "%c %#06x %-58s %10u %7u.%03u s\n", c->flag == 2 ? '*' : ' ',
		   c->off, c->name, val, val / ticks_per_sec,
		   (unsigned int)((u64)(val % ticks_per_sec) * 1000 / ticks_per_sec));
}

static int counters_show(struct seq_file *s, void *unused)
{
	unsigned int i;

	for (i = 0; i < NBTC; i++)
		show_ctr(s, &adlp_btc_ctrs[i], readl(ssram + adlp_btc_ctrs[i].off), BTC_TICKS_PER_SEC);
	for (i = 0; i < NER; i++)
		show_ctr(s, &adlp_er_ctrs[i], readl(ssram + adlp_er_ctrs[i].off), ER_TICKS_PER_SEC);
	return 0;
}
DEFINE_SHOW_ATTRIBUTE(counters);

static int last_suspend_show(struct seq_file *s, void *unused)
{
	unsigned int i;

	guard(mutex)(&snap_lock);
	if (!have_delta) {
		seq_puts(s, "no suspend recorded yet\n");
		return 0;
	}
	for (i = 0; i < NBTC; i++)
		if (delta_btc[i])
			show_ctr(s, &adlp_btc_ctrs[i], delta_btc[i], BTC_TICKS_PER_SEC);
	for (i = 0; i < NER; i++)
		if (delta_er[i])
			show_ctr(s, &adlp_er_ctrs[i], delta_er[i], ER_TICKS_PER_SEC);
	return 0;
}
DEFINE_SHOW_ATTRIBUTE(last_suspend);

static int pmc_blockers_pm_notify(struct notifier_block *nb, unsigned long action,
				  void *data)
{
	u32 btc[NBTC], er[NER];
	unsigned int i;

	guard(mutex)(&snap_lock);
	switch (action) {
	case PM_SUSPEND_PREPARE:
		snapshot(pre_btc, pre_er);
		have_pre = true;
		break;
	case PM_POST_SUSPEND:
		if (!have_pre)
			break;
		snapshot(btc, er);
		for (i = 0; i < NBTC; i++)	/* u32 subtraction handles wrap */
			delta_btc[i] = btc[i] - pre_btc[i];
		for (i = 0; i < NER; i++)
			delta_er[i] = er[i] - pre_er[i];
		have_pre = false;
		have_delta = true;
		break;
	}
	return NOTIFY_DONE;
}

static struct notifier_block pmc_blockers_pm_nb = {
	.notifier_call = pmc_blockers_pm_notify,
};

static int enable_energy_reporting(void)
{
	void __iomem *pwrm;
	int ret = 0;
	u32 v;

	pwrm = ioremap(PWRM_BASE, PWRM_LEN);
	if (!pwrm)
		return -ENOMEM;
	if (!(readl(pwrm + PWRM_ER_CAP) & BIT(2))) {
		pr_warn("energy reporting not supported (PWRM+%#x=%#x)\n",
			PWRM_ER_CAP, readl(pwrm + PWRM_ER_CAP));
		ret = -ENODEV;
	} else {
		v = readl(pwrm + PWRM_ER_CTL);
		writel(v | BIT(1), pwrm + PWRM_ER_CTL);
		pr_info("energy reporting enabled (PWRM+%#x %#x -> %#x)\n",
			PWRM_ER_CTL, v, readl(pwrm + PWRM_ER_CTL));
	}
	iounmap(pwrm);
	return ret;
}

static const struct x86_cpu_id pmc_blockers_cpu_ids[] = {
	X86_MATCH_VFM(INTEL_ALDERLAKE_L, NULL),
	{}
};

static int __init pmc_blockers_init(void)
{
	resource_size_t start;
	u16 cmd;
	int ret;

	if (!x86_match_cpu(pmc_blockers_cpu_ids))
		return -ENODEV;

	ssram_pdev = pci_get_domain_bus_and_slot(0, 0, SSRAM_DEVFN);
	if (!ssram_pdev)
		return -ENODEV;
	if (ssram_pdev->vendor != PCI_VENDOR_ID_INTEL || ssram_pdev->device != SSRAM_DID) {
		ret = -ENODEV;
		goto err_put;
	}

	start = pci_resource_start(ssram_pdev, 0);
	if (!start || pci_resource_len(ssram_pdev, 0) < SSRAM_LEN) {
		ret = -ENODEV;
		goto err_put;
	}

	/* BAR decode is off after boot; restore the original value on unload */
	pci_read_config_word(ssram_pdev, PCI_COMMAND, &ssram_cmd_saved);
	cmd = ssram_cmd_saved | PCI_COMMAND_MEMORY;
	if (cmd != ssram_cmd_saved)
		pci_write_config_word(ssram_pdev, PCI_COMMAND, cmd);

	ssram = ioremap(start, SSRAM_LEN);
	if (!ssram) {
		ret = -ENOMEM;
		goto err_cmd;
	}

	if (enable_er)
		enable_energy_reporting();

	ret = register_pm_notifier(&pmc_blockers_pm_nb);
	if (ret)
		goto err_unmap;

	dbg_dir = debugfs_create_dir(KBUILD_MODNAME, NULL);
	debugfs_create_file("counters", 0444, dbg_dir, NULL, &counters_fops);
	debugfs_create_file("last_suspend", 0444, dbg_dir, NULL, &last_suspend_fops);

	pr_info("Shared SRAM at %pa, %zu BTC + %zu ER counters\n", &start, NBTC, NER);
	return 0;

err_unmap:
	iounmap(ssram);
err_cmd:
	if (cmd != ssram_cmd_saved)
		pci_write_config_word(ssram_pdev, PCI_COMMAND, ssram_cmd_saved);
err_put:
	pci_dev_put(ssram_pdev);
	return ret;
}

static void __exit pmc_blockers_exit(void)
{
	debugfs_remove_recursive(dbg_dir);
	unregister_pm_notifier(&pmc_blockers_pm_nb);
	iounmap(ssram);
	pci_write_config_word(ssram_pdev, PCI_COMMAND, ssram_cmd_saved);
	pci_dev_put(ssram_pdev);
}

module_init(pmc_blockers_init);
module_exit(pmc_blockers_exit);

MODULE_DESCRIPTION("Alder Lake-P PMC S0ix blocker counters (Shared SRAM) via debugfs");
MODULE_LICENSE("GPL");
