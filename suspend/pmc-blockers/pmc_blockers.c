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
 * The PMC firmware also logs its power-management events (LPM mode enter,
 * S0ix entry/abort/exit, idle monitor, sideband packets) to a trace ring in
 * the same SRAM: 0x3c00..0x3dff, write pointer (PMC address) at +0x0c, data
 * 0x3c14..0x3dfc wrapping. A record is [args (reverse order)] [nargs << 24 |
 * code] [timestamp]; it ends just before the write pointer. The timestamp is
 * the PMC's free-running Timer0; its clock rate is not known.
 *
 * debugfs (pmc_blockers/):
 *   counters            current raw value of every named counter
 *   last_suspend        per-counter delta across the last system suspend
 *                       ('*' = counter intelpep reports as a blocker)
 *   trace               decoded trace ring, oldest record first
 *   last_suspend_trace  trace records logged during the last system suspend
 *
 * For s2idle the "last suspend" window is the LPS0 window (snapshots from
 * the ACPI LPS0 prepare/restore hooks, i.e. after the last device suspended
 * and before the first resumed), so device suspend/resume activity does not
 * pollute it. Other sleep states fall back to the PM notifier window.
 *
 * The PMC_* counters only count once energy reporting is enabled
 * (PWRM+0x1048 bit 1, as intelpep does); enable_er=1 sets that bit.
 */

#define pr_fmt(fmt) KBUILD_MODNAME ": " fmt

#include <linux/acpi.h>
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
#define PWRM_LPM_LATCH		0x1c3c	/* 6 status words latched at C10 entry */
#define LPM_WORDS		6
#define PWRM_PPFEAR		0x1d90	/* IP power-gating status, 1 = gated */
#define PPFEAR_WORDS		4

#define TRACE_OFF		0x3c00
#define TRACE_DWORDS		0x80
#define TRACE_WP		3		/* dword index of the write pointer */
#define TRACE_D0		5		/* first data dword (0x3c14) */
#define TRACE_N			(TRACE_DWORDS - TRACE_D0)
#define TRACE_PMC_ADDR		0xfe013c00	/* PMC address of host offset 0x3c00 */
#define TRACE_MAX_ARGS		8
#define TRACE_MAX_RECS		(TRACE_N / 2)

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
static void __iomem *pwrm;
static u32 lpm_latch[LPM_WORDS];
static u32 ppfear_pre[PPFEAR_WORDS];
static bool have_trace;
static bool in_lps0;		/* LPS0 hooks own the current snapshot */

struct trace_rec {
	u32 code;
	u32 ts;
	unsigned int nargs;
	int start;		/* unwrapped ring position of the first arg */
};

/* snapshots and decode scratch, all under snap_lock */
static u32 pre_trace[TRACE_DWORDS], post_trace[TRACE_DWORDS], cur_trace[TRACE_DWORDS];
static struct trace_rec trace_recs[TRACE_MAX_RECS];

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
	seq_puts(s, "PPFEAR at suspend entry:");
	for (i = 0; i < PPFEAR_WORDS; i++)
		seq_printf(s, " %08x", ppfear_pre[i]);
	seq_putc(s, '\n');
	seq_puts(s, "LPM status latched at last C10 entry (clk pg d3 vnn vnn_misc signal):");
	for (i = 0; i < LPM_WORDS; i++)
		seq_printf(s, " %08x", lpm_latch[i]);
	seq_putc(s, '\n');
	for (i = 0; i < NBTC; i++)
		if (delta_btc[i])
			show_ctr(s, &adlp_btc_ctrs[i], delta_btc[i], BTC_TICKS_PER_SEC);
	for (i = 0; i < NER; i++)
		if (delta_er[i])
			show_ctr(s, &adlp_er_ctrs[i], delta_er[i], ER_TICKS_PER_SEC);
	return 0;
}
DEFINE_SHOW_ATTRIBUTE(last_suspend);

static void trace_read(u32 *w)
{
	unsigned int i;

	for (i = 0; i < TRACE_DWORDS; i++)
		w[i] = readl(ssram + TRACE_OFF + 4 * i);
}

static u32 ring_at(const u32 *w, int pos)
{
	return w[TRACE_D0 + ((pos - TRACE_D0) % TRACE_N + TRACE_N) % TRACE_N];
}

/* write pointer as a dword index into w[], or -1 if the ring is not set up */
static int trace_wp(const u32 *w)
{
	u32 wp = w[TRACE_WP];

	if (wp & 3 || wp < TRACE_PMC_ADDR + 4 * TRACE_D0 ||
	    wp > TRACE_PMC_ADDR + 4 * TRACE_DWORDS)
		return -1;
	return (wp - TRACE_PMC_ADDR) / 4;
}

/*
 * Walk the ring backwards from its write pointer, newest record first. If
 * stop_w is given, stop at its newest record (the ring as it was then);
 * *found tells whether that record was reached, i.e. nothing was lost.
 */
static int trace_walk(const u32 *w, const u32 *stop_w, struct trace_rec *r,
		      bool *found)
{
	int p = trace_wp(w), stop_p = -1, used = 0, cnt = 0;
	u32 stop_ts = 0, hdr;
	unsigned int n;

	if (found)
		*found = false;
	if (p < 0)
		return -EIO;
	if (stop_w) {
		stop_p = trace_wp(stop_w);
		if (stop_p >= 0)
			stop_ts = ring_at(stop_w, stop_p - 1);
	}

	while (used + 2 <= TRACE_N && cnt < TRACE_MAX_RECS) {
		if (stop_p >= 0 && (p - stop_p) % TRACE_N == 0 &&
		    ring_at(w, p - 1) == stop_ts) {
			*found = true;
			break;
		}
		hdr = ring_at(w, p - 2);
		n = hdr >> 24;
		if (!hdr || n > TRACE_MAX_ARGS || used + 2 + n > TRACE_N)
			break;
		r[cnt].code = hdr & 0xffffff;
		r[cnt].ts = ring_at(w, p - 1);
		r[cnt].nargs = n;
		r[cnt].start = p - 2 - n;
		cnt++;
		p -= 2 + n;
		used += 2 + n;
	}
	return cnt;
}

/* names from the PMC firmware (PMCC000) trace call sites */
static const char *trace_name(u32 code)
{
	switch (code) {
	case 0x2800: return "LPM_ENTER";
	case 0x2801: return "LPM_ENTER_DONE";
	case 0x2802: return "S0IX_ENTRY";
	case 0x2803: return "S0IX_ENTRY_DONE";
	case 0x2804: return "S0IX_EXIT";
	case 0x2805: return "S0IX_EXIT_DONE";
	case 0x2806: return "S0IX_ABORT";
	case 0x2807: return "S0IX_ABORT_DONE";
	case 0x2808: return "S0IX_EXIT_HELPER";
	case 0x2809: return "S0IX_EXIT_HELPER_DONE";
	case 0x2300: return "SB_RX_PACKET";	/* eSPI OOB (EC PECI) packet */
	}
	if (code >= 0x2301 && code <= 0x2305)
		return "SB_RX_STEP";
	if (code >= 0x2b00 && code <= 0x2b07)
		return "IDLE_MONITOR";
	if (code >= 0x2900 && code <= 0x29ff)
		return "IDLE_SCAN";
	if (code >= 0x2100 && code <= 0x2aff)
		return "IPC_SB_CMD";
	if (code >= 0x100 && code <= 0x10a)
		return "BOOT";
	return "";
}

static void trace_show(struct seq_file *s, const u32 *w, const u32 *stop_w)
{
	struct trace_rec *r = trace_recs;
	unsigned int lpm = 0, entry = 0, abort = 0, exit = 0, sb = 0;
	bool found;
	int cnt, i, k;

	cnt = trace_walk(w, stop_w, r, &found);
	if (cnt < 0) {
		seq_printf(s, "trace ring not initialized (write pointer %#x)\n", w[TRACE_WP]);
		return;
	}

	for (i = 0; i < cnt; i++) {
		lpm += r[i].code == 0x2800;
		entry += r[i].code == 0x2802;
		abort += r[i].code == 0x2806;
		exit += r[i].code == 0x2804;
		sb += r[i].code == 0x2300;
	}
	seq_printf(s, "%d records: LPM_ENTER %u, S0IX_ENTRY %u, S0IX_ABORT %u, S0IX_EXIT %u, SB_RX_PACKET %u\n",
		   cnt, lpm, entry, abort, exit, sb);
	if (stop_w && !found)
		seq_puts(s, "ring wrapped: older records of this suspend were overwritten\n");

	for (i = cnt - 1; i >= 0; i--) {
		seq_printf(s, "%#010x %+11d %#06x %s", r[i].ts,
			   i == cnt - 1 ? 0 : (int)(r[i].ts - r[i + 1].ts),
			   r[i].code, trace_name(r[i].code));
		for (k = 0; k < r[i].nargs; k++)
			seq_printf(s, " %#x", ring_at(w, r[i].start + k));
		seq_putc(s, '\n');
	}
}

static int trace_show_cur(struct seq_file *s, void *unused)
{
	guard(mutex)(&snap_lock);
	trace_read(cur_trace);
	trace_show(s, cur_trace, NULL);
	return 0;
}

static int trace_open(struct inode *inode, struct file *file)
{
	return single_open(file, trace_show_cur, NULL);
}

static const struct file_operations trace_fops = {
	.owner		= THIS_MODULE,
	.open		= trace_open,
	.read		= seq_read,
	.llseek		= seq_lseek,
	.release	= single_release,
};

static int last_suspend_trace_show(struct seq_file *s, void *unused)
{
	guard(mutex)(&snap_lock);
	if (!have_trace) {
		seq_puts(s, "no suspend recorded yet\n");
		return 0;
	}
	trace_show(s, post_trace, pre_trace);
	return 0;
}
DEFINE_SHOW_ATTRIBUTE(last_suspend_trace);

/* callers hold snap_lock */
static void snap_pre(void)
{
	unsigned int i;

	for (i = 0; pwrm && i < PPFEAR_WORDS; i++)
		ppfear_pre[i] = readl(pwrm + PWRM_PPFEAR + 4 * i);
	snapshot(pre_btc, pre_er);
	trace_read(pre_trace);
	have_pre = true;
}

static void snap_post(void)
{
	static u32 btc[NBTC], er[NER];
	unsigned int i;

	if (!have_pre)
		return;
	/* latched at the last C10 entry: in the LPS0 window that is during sleep */
	for (i = 0; pwrm && i < LPM_WORDS; i++)
		lpm_latch[i] = readl(pwrm + PWRM_LPM_LATCH + 4 * i);
	snapshot(btc, er);
	trace_read(post_trace);
	for (i = 0; i < NBTC; i++)	/* u32 subtraction handles wrap */
		delta_btc[i] = btc[i] - pre_btc[i];
	for (i = 0; i < NER; i++)
		delta_er[i] = er[i] - pre_er[i];
	have_pre = false;
	have_delta = true;
	have_trace = true;
}

static void pmc_blockers_lps0_prepare(void)
{
	guard(mutex)(&snap_lock);
	in_lps0 = true;
	snap_pre();
}

static void pmc_blockers_lps0_restore(void)
{
	guard(mutex)(&snap_lock);
	snap_post();
}

static struct acpi_s2idle_dev_ops pmc_blockers_lps0_ops = {
	.prepare = pmc_blockers_lps0_prepare,
	.restore = pmc_blockers_lps0_restore,
};

static bool lps0_registered;

static int pmc_blockers_pm_notify(struct notifier_block *nb, unsigned long action,
				  void *data)
{
	guard(mutex)(&snap_lock);
	switch (action) {
	case PM_SUSPEND_PREPARE:
		in_lps0 = false;
		snap_pre();
		break;
	case PM_POST_SUSPEND:
		if (in_lps0)		/* already taken in the LPS0 window */
			in_lps0 = false;
		else
			snap_post();
		break;
	}
	return NOTIFY_DONE;
}

static struct notifier_block pmc_blockers_pm_nb = {
	.notifier_call = pmc_blockers_pm_notify,
};

static int enable_energy_reporting(void)
{
	void __iomem *base;
	int ret = 0;
	u32 v;

	base = ioremap(PWRM_BASE, PWRM_LEN);
	if (!base)
		return -ENOMEM;
	if (!(readl(base + PWRM_ER_CAP) & BIT(2))) {
		pr_warn("energy reporting not supported (PWRM+%#x=%#x)\n",
			PWRM_ER_CAP, readl(base + PWRM_ER_CAP));
		ret = -ENODEV;
	} else {
		v = readl(base + PWRM_ER_CTL);
		writel(v | BIT(1), base + PWRM_ER_CTL);
		pr_info("energy reporting enabled (PWRM+%#x %#x -> %#x)\n",
			PWRM_ER_CTL, v, readl(base + PWRM_ER_CTL));
	}
	iounmap(base);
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
	pwrm = ioremap(PWRM_BASE, PWRM_LEN);

	ret = register_pm_notifier(&pmc_blockers_pm_nb);
	if (ret)
		goto err_unmap;

	lps0_registered = !acpi_register_lps0_dev(&pmc_blockers_lps0_ops);

	dbg_dir = debugfs_create_dir(KBUILD_MODNAME, NULL);
	debugfs_create_file("counters", 0444, dbg_dir, NULL, &counters_fops);
	debugfs_create_file("last_suspend", 0444, dbg_dir, NULL, &last_suspend_fops);
	debugfs_create_file("trace", 0444, dbg_dir, NULL, &trace_fops);
	debugfs_create_file("last_suspend_trace", 0444, dbg_dir, NULL,
			    &last_suspend_trace_fops);

	pr_info("Shared SRAM at %pa, %zu BTC + %zu ER counters%s\n", &start, NBTC, NER,
		lps0_registered ? ", LPS0 window" : "");
	return 0;

err_unmap:
	if (pwrm)
		iounmap(pwrm);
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
	if (lps0_registered)
		acpi_unregister_lps0_dev(&pmc_blockers_lps0_ops);
	unregister_pm_notifier(&pmc_blockers_pm_nb);
	if (pwrm)
		iounmap(pwrm);
	iounmap(ssram);
	pci_write_config_word(ssram_pdev, PCI_COMMAND, ssram_cmd_saved);
	pci_dev_put(ssram_pdev);
}

module_init(pmc_blockers_init);
module_exit(pmc_blockers_exit);

MODULE_DESCRIPTION("Alder Lake-P PMC S0ix blocker counters (Shared SRAM) via debugfs");
MODULE_LICENSE("GPL");
