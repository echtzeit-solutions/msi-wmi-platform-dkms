// SPDX-License-Identifier: GPL-2.0-only
/*
 * rtc_awac - RTC class device on the ACPI Time and Alarm Device (AWAC).
 *
 * On MS-16V5 (Alder Lake-P) the firmware disables the legacy CMOS RTC in ACPI
 * (PNP0B00 _STA = 0) and provides an AWAC time-and-alarm device (ACPI000E),
 * but x86 Linux registers rtc_cmos anyway and uses it for timed wakeups
 * (rtcwake, alarmtimer: suspend-then-hibernate, desktop schedulers). For an
 * armed CMOS alarm rtc_cmos enables the ACPI RTC fixed wake event, and while
 * that is enabled the PCH keeps the AON3 clock partition requested and never
 * asserts SLP_S0#: s2idle never reaches S0ix.
 *
 * This driver exposes the AWAC as an RTC: time through _GRT/_SRT (the same
 * CMOS clock, kept in UTC like rtc_cmos does), the alarm through both wake
 * timers (_STV, AC and DC, seconds from now; PWRM 0x1800/0x1804). The AWAC
 * only raises its GPE as a wake event from a low-power state, so a delayed
 * work item reports the alarm interrupt when it comes due while awake; after
 * an AWAC wake it runs right after resume (Notify(AWAC, 2) is handled too).
 *
 * Boot with initcall_blacklist=cmos_init so that this is rtc0 and the only
 * RTC alarmtimer and rtcwake can use.
 */

#define pr_fmt(fmt) KBUILD_MODNAME ": " fmt

#include <linux/acpi.h>
#include <linux/module.h>
#include <linux/platform_device.h>
#include <linux/rtc.h>
#include <linux/workqueue.h>

#define TAD_HID			"ACPI000E"
#define TAD_AC_TIMER		0
#define TAD_DC_TIMER		1
#define TAD_WAKE_DISABLED	0xffffffff
#define TAD_TZ_UNSPECIFIED	0x07ff
#define TAD_NOTIFY_WAKE		0x02

/* ACPI 6.x 9.18.3 real time buffer */
struct tad_rt {
	u16 year;
	u8 month;
	u8 day;
	u8 hour;
	u8 minute;
	u8 second;
	u8 valid;
	u16 msec;
	s16 tz;
	u8 daylight;
	u8 padding[3];
} __packed;

struct rtc_awac {
	struct acpi_device *tad;
	struct rtc_device *rtc;
	struct mutex lock;		/* alarm state */
	time64_t alarm;
	bool alarm_enabled;
	struct delayed_work alarm_work;
};

static struct platform_device *awac_pdev;

static int tad_grt(struct rtc_awac *a, struct rtc_time *tm)
{
	struct acpi_buffer out = { ACPI_ALLOCATE_BUFFER, NULL };
	union acpi_object *obj;
	struct tad_rt rt;
	acpi_status status;
	int ret = 0;

	status = acpi_evaluate_object(a->tad->handle, "_GRT", NULL, &out);
	if (ACPI_FAILURE(status))
		return -EIO;
	obj = out.pointer;
	if (!obj || obj->type != ACPI_TYPE_BUFFER || obj->buffer.length < sizeof(rt)) {
		ret = -EIO;
		goto out;
	}
	memcpy(&rt, obj->buffer.pointer, sizeof(rt));
	if (!rt.valid || rt.year < 1900 || !rt.month || rt.month > 12 || !rt.day) {
		ret = -EINVAL;
		goto out;
	}
	*tm = (struct rtc_time) {
		.tm_year = rt.year - 1900, .tm_mon = rt.month - 1, .tm_mday = rt.day,
		.tm_hour = rt.hour, .tm_min = rt.minute, .tm_sec = rt.second,
	};
	ret = rtc_valid_tm(tm);
out:
	ACPI_FREE(obj);
	return ret;
}

static int tad_stv(struct rtc_awac *a, u32 timer, u32 value)
{
	union acpi_object args[] = {
		{ .integer = { .type = ACPI_TYPE_INTEGER, .value = timer } },
		{ .integer = { .type = ACPI_TYPE_INTEGER, .value = value } },
	};
	struct acpi_object_list arg_list = { .pointer = args, .count = ARRAY_SIZE(args) };
	unsigned long long ret;
	acpi_status status;

	status = acpi_evaluate_integer(a->tad->handle, "_STV", &arg_list, &ret);
	if (ACPI_FAILURE(status) || ret)
		return -EIO;
	return 0;
}

static int awac_set_timers(struct rtc_awac *a, u32 value)
{
	int ret;

	ret = tad_stv(a, TAD_AC_TIMER, value);
	if (!ret)
		ret = tad_stv(a, TAD_DC_TIMER, value);
	return ret;
}

/* caller holds a->lock */
static int awac_program(struct rtc_awac *a)
{
	struct rtc_time now;
	time64_t delta;
	int ret;

	cancel_delayed_work(&a->alarm_work);
	if (!a->alarm_enabled)
		return awac_set_timers(a, TAD_WAKE_DISABLED);

	ret = tad_grt(a, &now);
	if (ret)
		return ret;
	delta = a->alarm - rtc_tm_to_time64(&now);
	if (delta < 1)
		delta = 1;
	if (delta >= TAD_WAKE_DISABLED)
		return -ERANGE;
	mod_delayed_work(system_wq, &a->alarm_work, secs_to_jiffies(delta));
	return awac_set_timers(a, delta);
}

static void awac_fire(struct rtc_awac *a)
{
	scoped_guard(mutex, &a->lock) {
		if (!a->alarm_enabled)
			return;
		a->alarm_enabled = false;	/* one-shot */
		cancel_delayed_work(&a->alarm_work);
		awac_set_timers(a, TAD_WAKE_DISABLED);
	}
	rtc_update_irq(a->rtc, 1, RTC_AF | RTC_IRQF);
}

static void awac_alarm_work(struct work_struct *work)
{
	struct rtc_awac *a = container_of(work, struct rtc_awac, alarm_work.work);
	struct rtc_time now;
	time64_t left;

	if (tad_grt(a, &now))
		return;
	scoped_guard(mutex, &a->lock) {
		if (!a->alarm_enabled)
			return;
		left = a->alarm - rtc_tm_to_time64(&now);
		if (left > 0) {		/* jiffies ran ahead of the RTC */
			mod_delayed_work(system_wq, &a->alarm_work, secs_to_jiffies(left));
			return;
		}
	}
	awac_fire(a);
}

static int awac_read_time(struct device *dev, struct rtc_time *tm)
{
	return tad_grt(dev_get_drvdata(dev), tm);
}

static int awac_set_time(struct device *dev, struct rtc_time *tm)
{
	struct rtc_awac *a = dev_get_drvdata(dev);
	struct tad_rt rt = {
		.year = tm->tm_year + 1900, .month = tm->tm_mon + 1, .day = tm->tm_mday,
		.hour = tm->tm_hour, .minute = tm->tm_min, .second = tm->tm_sec,
		.tz = TAD_TZ_UNSPECIFIED,
	};
	union acpi_object arg = {
		.buffer = { .type = ACPI_TYPE_BUFFER, .length = sizeof(rt), .pointer = (u8 *)&rt },
	};
	struct acpi_object_list arg_list = { .pointer = &arg, .count = 1 };
	unsigned long long ret;
	acpi_status status;

	status = acpi_evaluate_integer(a->tad->handle, "_SRT", &arg_list, &ret);
	if (ACPI_FAILURE(status) || ret)
		return -EIO;

	/* the timers count seconds from now: keep the alarm at its absolute time */
	guard(mutex)(&a->lock);
	return a->alarm_enabled ? awac_program(a) : 0;
}

static int awac_read_alarm(struct device *dev, struct rtc_wkalrm *alrm)
{
	struct rtc_awac *a = dev_get_drvdata(dev);

	guard(mutex)(&a->lock);
	rtc_time64_to_tm(a->alarm, &alrm->time);
	alrm->enabled = a->alarm_enabled;
	alrm->pending = 0;
	return 0;
}

static int awac_set_alarm(struct device *dev, struct rtc_wkalrm *alrm)
{
	struct rtc_awac *a = dev_get_drvdata(dev);

	guard(mutex)(&a->lock);
	a->alarm = rtc_tm_to_time64(&alrm->time);
	a->alarm_enabled = alrm->enabled;
	return awac_program(a);
}

static int awac_alarm_irq_enable(struct device *dev, unsigned int enabled)
{
	struct rtc_awac *a = dev_get_drvdata(dev);

	guard(mutex)(&a->lock);
	a->alarm_enabled = enabled;
	return awac_program(a);
}

static const struct rtc_class_ops awac_rtc_ops = {
	.read_time		= awac_read_time,
	.set_time		= awac_set_time,
	.read_alarm		= awac_read_alarm,
	.set_alarm		= awac_set_alarm,
	.alarm_irq_enable	= awac_alarm_irq_enable,
};

static void awac_notify(acpi_handle handle, u32 event, void *data)
{
	struct rtc_awac *a = data;

	if (event == TAD_NOTIFY_WAKE)
		awac_fire(a);
}

static int awac_probe(struct platform_device *pdev)
{
	struct rtc_awac *a;
	int ret;

	a = devm_kzalloc(&pdev->dev, sizeof(*a), GFP_KERNEL);
	if (!a)
		return -ENOMEM;
	mutex_init(&a->lock);
	INIT_DELAYED_WORK(&a->alarm_work, awac_alarm_work);
	a->tad = acpi_dev_get_first_match_dev(TAD_HID, NULL, -1);
	if (!a->tad)
		return -ENODEV;
	ret = devm_add_action_or_reset(&pdev->dev, (void (*)(void *))acpi_dev_put, a->tad);
	if (ret)
		return ret;
	if (!acpi_has_method(a->tad->handle, "_GRT") || !acpi_has_method(a->tad->handle, "_STV"))
		return -ENODEV;
	platform_set_drvdata(pdev, a);

	/* the AWAC wake GPE is armed by acpi_tad on the TAD device itself */
	device_init_wakeup(&pdev->dev, true);

	a->rtc = devm_rtc_allocate_device(&pdev->dev);
	if (IS_ERR(a->rtc))
		return PTR_ERR(a->rtc);
	a->rtc->ops = &awac_rtc_ops;
	a->rtc->range_min = RTC_TIMESTAMP_BEGIN_2000;
	a->rtc->range_max = RTC_TIMESTAMP_END_2099;
	clear_bit(RTC_FEATURE_UPDATE_INTERRUPT, a->rtc->features);

	awac_set_timers(a, TAD_WAKE_DISABLED);
	ret = acpi_install_notify_handler(a->tad->handle, ACPI_DEVICE_NOTIFY, awac_notify, a);
	if (ACPI_FAILURE(ret))
		return -EIO;

	ret = devm_rtc_register_device(a->rtc);
	if (ret) {
		acpi_remove_notify_handler(a->tad->handle, ACPI_DEVICE_NOTIFY, awac_notify);
		return ret;
	}
	dev_info(&pdev->dev, "%s on %s\n", dev_name(&a->rtc->dev), acpi_dev_name(a->tad));
	return 0;
}

static void awac_remove(struct platform_device *pdev)
{
	struct rtc_awac *a = platform_get_drvdata(pdev);

	acpi_remove_notify_handler(a->tad->handle, ACPI_DEVICE_NOTIFY, awac_notify);
	cancel_delayed_work_sync(&a->alarm_work);
	awac_set_timers(a, TAD_WAKE_DISABLED);
}

static struct platform_driver awac_driver = {
	.probe	= awac_probe,
	.remove	= awac_remove,
	.driver	= { .name = "rtc-awac" },
};

static int __init rtc_awac_init(void)
{
	int ret;

	if (!acpi_dev_present(TAD_HID, NULL, -1))
		return -ENODEV;
	ret = platform_driver_register(&awac_driver);
	if (ret)
		return ret;
	awac_pdev = platform_device_register_simple("rtc-awac", -1, NULL, 0);
	if (IS_ERR(awac_pdev)) {
		platform_driver_unregister(&awac_driver);
		return PTR_ERR(awac_pdev);
	}
	return 0;
}

static void __exit rtc_awac_exit(void)
{
	platform_device_unregister(awac_pdev);
	platform_driver_unregister(&awac_driver);
}

module_init(rtc_awac_init);
module_exit(rtc_awac_exit);

MODULE_DESCRIPTION("RTC class device on the ACPI Time and Alarm Device (AWAC)");
MODULE_SOFTDEP("pre: acpi_tad");
MODULE_LICENSE("GPL");
