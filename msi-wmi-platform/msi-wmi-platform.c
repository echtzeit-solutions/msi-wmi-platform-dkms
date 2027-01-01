// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Linux driver for WMI platform features on MSI notebooks and handhelds.
 *
 * Copyright (C) 2024-2025 Armin Wolf <W_Armin@gmx.de>
 * Copyright (C) 2025 Antheas Kapenekakis <lkml@antheas.dev>
 */

#define pr_format(fmt) KBUILD_MODNAME ": " fmt

#include <linux/acpi.h>
#include <linux/bits.h>
#include <linux/bitfield.h>
#include <linux/cleanup.h>
#include <linux/debugfs.h>
#include <linux/device.h>
#include <linux/device/driver.h>
#include <linux/dmi.h>
#include <linux/errno.h>
#include <linux/fixp-arith.h>
#include <linux/platform_profile.h>
#include <linux/hwmon.h>
#include <linux/hwmon-sysfs.h>
#include <linux/leds.h>
#include <linux/kernel.h>
#include <linux/kstrtox.h>
#include <linux/minmax.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/printk.h>
#include <linux/rwsem.h>
#include <linux/security.h>
#include <linux/string.h>
#include <linux/suspend.h>
#include <linux/sysfs.h>
#include <linux/types.h>
#include <linux/wmi.h>
#include <acpi/battery.h>

#include <linux/unaligned.h>

#include "firmware_attributes_class.h"

#define DRIVER_NAME	"msi-wmi-platform"

#define MSI_PLATFORM_GUID	"ABBC0F6E-8EA1-11D1-00A0-C90629100000"

#define MSI_WMI_PLATFORM_INTERFACE_VERSION	2

/* Get_WMI() WMI method */
#define MSI_PLATFORM_WMI_MAJOR_OFFSET	1
#define MSI_PLATFORM_WMI_MINOR_OFFSET	2

/* Get_EC() and Set_EC() WMI methods */
#define MSI_PLATFORM_EC_FLAGS_OFFSET	1
#define MSI_PLATFORM_EC_MINOR_MASK	GENMASK(3, 0)
#define MSI_PLATFORM_EC_MAJOR_MASK	GENMASK(5, 4)
#define MSI_PLATFORM_EC_CHANGED_PAGE	BIT(6)
#define MSI_PLATFORM_EC_IS_TIGERLAKE	BIT(7)
#define MSI_PLATFORM_EC_VERSION_OFFSET	2

/* Get_Fan() and Set_Fan() WMI methods */
#define MSI_PLATFORM_FAN_SUBFEATURE_FAN_SPEED		0x0
#define MSI_PLATFORM_FAN_SUBFEATURE_CPU_FAN_TABLE	0x1
#define MSI_PLATFORM_FAN_SUBFEATURE_GPU_FAN_TABLE	0x2
#define MSI_PLATFORM_FAN_SUBFEATURE_CPU_TEMP_TABLE	0x1
#define MSI_PLATFORM_FAN_SUBFEATURE_GPU_TEMP_TABLE	0x2

/* One EC curve table as carried by the WMI buffers. */
#define MSI_EC_CURVE_TABLE_SIZE		32

/* Get_AP() and Set_AP() WMI methods */
#define MSI_PLATFORM_AP_SUBFEATURE_FAN_MODE	0x1
#define MSI_PLATFORM_AP_FAN_FLAGS_OFFSET	1
#define MSI_PLATFORM_AP_ENABLE_FAN_TABLES	BIT(7)

/* Get_Data() and Set_Data() Shift Mode Register */
#define MSI_PLATFORM_SHIFT_ADDR		0xd2
#define MSI_PLATFORM_SHIFT_DISABLE	BIT(7)
#define MSI_PLATFORM_SHIFT_ENABLE	(BIT(7) | BIT(6))
#define MSI_PLATFORM_SHIFT_SPORT	(MSI_PLATFORM_SHIFT_ENABLE + 4)
#define MSI_PLATFORM_SHIFT_COMFORT	(MSI_PLATFORM_SHIFT_ENABLE + 0)
#define MSI_PLATFORM_SHIFT_GREEN	(MSI_PLATFORM_SHIFT_ENABLE + 1)
#define MSI_PLATFORM_SHIFT_ECO		(MSI_PLATFORM_SHIFT_ENABLE + 2)
#define MSI_PLATFORM_SHIFT_USER		(MSI_PLATFORM_SHIFT_ENABLE + 3)

/* Get_Data() and Set_Data() Params */
#define MSI_PLATFORM_PL1_ADDR	0x50
#define MSI_PLATFORM_PL2_ADDR	0x51
#define MSI_PLATFORM_BAT_ADDR	0xd7

/* Webcam power: EC 0x2E bit1 (PXCT). Set = camera on (USB device enumerates),
 * clear = off (device de-enumerates from USB). A real hardware kill, gated by
 * the SupportedWebCam presence bit.
 */
#define MSI_PLATFORM_CAMERA_ADDR	0x2e
#define MSI_PLATFORM_CAMERA_BIT		1

/* Get_Data() EC firmware ID string (4-char prefix, e.g. "16V5") */
#define MSI_PLATFORM_ECID_ADDR	0xa0
#define MSI_PLATFORM_ECID_LEN	4

/* Get_Device() hardware-presence bitmap (subfeature 0x01; result in Data[1..]) */
#define MSI_PLATFORM_DEVICE_SUBFEATURE_PRESENCE	0x01

static bool force;
module_param_unsafe(force, bool, 0);
MODULE_PARM_DESC(force, "Force loading without checking for supported WMI interface versions");

static bool disable_control;
module_param(disable_control, bool, 0);
MODULE_PARM_DESC(disable_control,
		 "Disable control features (platform profile, charge threshold, fan curves)");

enum msi_wmi_platform_method {
	MSI_PLATFORM_GET_PACKAGE	= 0x01,
	MSI_PLATFORM_SET_PACKAGE	= 0x02,
	MSI_PLATFORM_GET_EC		= 0x03,
	MSI_PLATFORM_SET_EC		= 0x04,
	MSI_PLATFORM_GET_BIOS		= 0x05,
	MSI_PLATFORM_SET_BIOS		= 0x06,
	MSI_PLATFORM_GET_SMBUS		= 0x07,
	MSI_PLATFORM_SET_SMBUS		= 0x08,
	MSI_PLATFORM_GET_MASTER_BATTERY = 0x09,
	MSI_PLATFORM_SET_MASTER_BATTERY = 0x0a,
	MSI_PLATFORM_GET_SLAVE_BATTERY	= 0x0b,
	MSI_PLATFORM_SET_SLAVE_BATTERY	= 0x0c,
	MSI_PLATFORM_GET_TEMPERATURE	= 0x0d,
	MSI_PLATFORM_SET_TEMPERATURE	= 0x0e,
	MSI_PLATFORM_GET_THERMAL	= 0x0f,
	MSI_PLATFORM_SET_THERMAL	= 0x10,
	MSI_PLATFORM_GET_FAN		= 0x11,
	MSI_PLATFORM_SET_FAN		= 0x12,
	MSI_PLATFORM_GET_DEVICE		= 0x13,
	MSI_PLATFORM_SET_DEVICE		= 0x14,
	MSI_PLATFORM_GET_POWER		= 0x15,
	MSI_PLATFORM_SET_POWER		= 0x16,
	MSI_PLATFORM_GET_DEBUG		= 0x17,
	MSI_PLATFORM_SET_DEBUG		= 0x18,
	MSI_PLATFORM_GET_AP		= 0x19,
	MSI_PLATFORM_SET_AP		= 0x1a,
	MSI_PLATFORM_GET_DATA		= 0x1b,
	MSI_PLATFORM_SET_DATA		= 0x1c,
	MSI_PLATFORM_GET_WMI		= 0x1d,
};

struct msi_wmi_platform_model {
	bool dual_fans;		/* two hwmon fans instead of four (physical fan count) */
	bool force_control;	/* enable control even where the heuristic fails (handhelds) */
	bool deny_control;	/* disable control even where the heuristic passes */
	int pl_min;		/* Minimum PLx value */
	int pl1_max;		/* Maximum PL1 value */
	int pl2_max;		/* Maximum PL2 value */
};

/*
 * One full fan curve: the EC splits it across four tables, two speed tables
 * behind Get/Set_Fan and two temperature-breakpoint tables behind
 * Get/Set_Temperature. Snapshots of a curve (factory, or the user's across
 * suspend) are always whole, so the halves cannot drift apart.
 */
struct msi_wmi_platform_curves {
	u8 cpu_fan[MSI_EC_CURVE_TABLE_SIZE];
	u8 gpu_fan[MSI_EC_CURVE_TABLE_SIZE];
	u8 cpu_temp[MSI_EC_CURVE_TABLE_SIZE];
	u8 gpu_temp[MSI_EC_CURVE_TABLE_SIZE];
};

/*
 * Feature IDs. Each is independently detected (runtime capability + per-family
 * allow-list) and set up via the msi_features[] descriptor table. Order also
 * defines remove()/suspend()/resume() iteration order (profile before fan
 * curves on resume, matching the pre-refactor behavior).
 */
enum msi_feature_id {
	MSI_FEAT_HWMON,		/* fan/temp sensors; pwm control only if FAN_CURVES */
	MSI_FEAT_PROFILE,	/* platform_profile (shift mode) */
	MSI_FEAT_CHARGE,	/* charge_control_end_threshold */
	MSI_FEAT_FAN_CURVES,	/* pwm_enable + auto_point curve tables + restore */
	MSI_FEAT_LEDS,		/* status/USB/keyboard LED class devices */
	MSI_FEAT_CAMERA,	/* webcam power (camera_power), gated by SupportedWebCam */
	MSI_FEAT_COUNT
};

/*
 * Runtime capability cache, probed once at ->probe(). Mirrors how MSI Center
 * decides features: the interface/EC versions gate the ABI. Populated by
 * msi_wmi_platform_init() and _ec_init(), consumed by msi_control_supported().
 */
struct msi_wmi_platform_caps {
	bool wmi_valid;
	u8 wmi_major;
	bool is_tigerlake;
	bool webcam;		/* Get_Device(0x01) Data[1].1 == SupportedWebCam */
};

struct msi_wmi_platform_data {
	struct wmi_device *wdev;
	struct msi_wmi_platform_model *model;
	struct msi_wmi_platform_caps caps;
	struct mutex wmi_lock;	/* Necessary when calling WMI methods */
	struct device *ppdev;
	struct msi_wmi_platform_curves factory_curves;
	struct acpi_battery_hook battery_hook;
	struct device *fw_attrs_dev;
	struct kset *fw_attrs_kset;
	enum platform_profile_option cur_profile;	/* last-set profile, re-applied on resume */
	/* Fan state snapshotted at suspend, re-applied after firmware (S3/hibernate) resume. */
	struct msi_wmi_platform_curves saved_curves;
	bool fan_tables_enabled;
	bool curves_saved;	/* factory fan curves fully snapshotted -> safe to restore */
	DECLARE_BITMAP(features, MSI_FEAT_COUNT);	/* enabled features (msi_feature_id) */
};

static inline bool msi_feature_enabled(const struct msi_wmi_platform_data *data,
				       enum msi_feature_id id)
{
	return test_bit(id, data->features);
}

/*
 * Decide whether the control features (platform_profile, charge threshold, fan
 * curves) may be enabled. They have no runtime capability bit -- the generic EC
 * read/write always "succeeds" even on hardware that doesn't implement them --
 * so we gate them the same way MSI Center's own Features.IsSupport() does: an
 * MSI notebook/convertible with a modern (interface v2, Tigerlake+ EC) ABI.
 * This covers modern MSI notebooks generically, without a per-model table. A
 * per-family entry may still force-enable it (boards the heuristic misses, e.g.
 * handhelds) or deny it (known-incompatible models), and the disable_control
 * module parameter vetoes control unconditionally -- the user escape hatch for
 * a heuristic false positive.
 */
static bool msi_control_supported(struct msi_wmi_platform_data *data)
{
	const char *vendor, *chassis;
	unsigned long chassis_type;

	if (disable_control)
		return false;
	if (data->model->deny_control)
		return false;
	if (data->model->force_control)
		return true;

	vendor = dmi_get_system_info(DMI_SYS_VENDOR);
	/* DMI reports either "Micro-Star International…" or all-caps "MICRO-STAR…". */
	if (!vendor || (!strstr(vendor, "Micro-Star") && !strstr(vendor, "MICRO-STAR")))
		return false;

	/* SMBIOS chassis type: 0x0A Notebook or 0x1F Convertible (as MSI checks). */
	chassis = dmi_get_system_info(DMI_CHASSIS_TYPE);
	if (!chassis || kstrtoul(chassis, 10, &chassis_type))
		return false;
	if (chassis_type != 0x0a && chassis_type != 0x1f)
		return false;

	if (!data->caps.wmi_valid ||
	    data->caps.wmi_major < MSI_WMI_PLATFORM_INTERFACE_VERSION)
		return false;

	return data->caps.is_tigerlake;
}

enum msi_fw_attr_id {
	MSI_ATTR_PPT_PL1_SPL,
	MSI_ATTR_PPT_PL2_SPPT,
};

static const char *const msi_fw_attr_name[] = {
	[MSI_ATTR_PPT_PL1_SPL] = "ppt_pl1_spl",
	[MSI_ATTR_PPT_PL2_SPPT] = "ppt_pl2_sppt",
};

static const char *const msi_fw_attr_desc[] = {
	[MSI_ATTR_PPT_PL1_SPL] = "CPU Steady package limit (PL1/SPL)",
	[MSI_ATTR_PPT_PL2_SPPT] = "CPU Boost slow package limit (PL2/SPPT)",
};

#define MSI_ATTR_LANGUAGE_CODE "en_US.UTF-8"

struct msi_fw_attr {
	struct msi_wmi_platform_data *data;
	enum msi_fw_attr_id fw_attr_id;
	struct attribute_group attr_group;
	struct kobj_attribute display_name;
	struct kobj_attribute current_value;
	struct kobj_attribute min_value;
	struct kobj_attribute max_value;

	u32 min;
	u32 max;

	int (*get_value)(struct msi_wmi_platform_data *data,
			 struct msi_fw_attr *fw_attr, char *buf);
	ssize_t (*set_value)(struct msi_wmi_platform_data *data,
			     struct msi_fw_attr *fw_attr, const char *buf,
			     size_t count);
};

struct msi_wmi_platform_debugfs_data {
	struct msi_wmi_platform_data *data;
	enum msi_wmi_platform_method method;
	struct rw_semaphore buffer_lock;	/* Protects debugfs buffer */
	size_t length;
	u8 buffer[32];
};

static const char * const msi_wmi_platform_debugfs_names[] = {
	"get_package",
	"set_package",
	"get_ec",
	"set_ec",
	"get_bios",
	"set_bios",
	"get_smbus",
	"set_smbus",
	"get_master_battery",
	"set_master_battery",
	"get_slave_battery",
	"set_slave_battery",
	"get_temperature",
	"set_temperature",
	"get_thermal",
	"set_thermal",
	"get_fan",
	"set_fan",
	"get_device",
	"set_device",
	"get_power",
	"set_power",
	"get_debug",
	"set_debug",
	"get_ap",
	"set_ap",
	"get_data",
	"set_data",
	"get_wmi"
};

static struct msi_wmi_platform_model model_default = {};
/*
 * MSI Claw handhelds (MS-1T41/1T42/1T52). force_control: the generic notebook
 * heuristic (chassis 0x0A/0x1F) does not match a handheld chassis, but control
 * is known-good here. TDP limits are board-specific.
 */
static struct msi_wmi_platform_model model_gen1 = {
	.dual_fans = true,
	.force_control = true,
	.pl_min = 8,
	.pl1_max = 43,
	.pl2_max = 45
};
static struct msi_wmi_platform_model model_gen2 = {
	.dual_fans = true,
	.force_control = true,
	.pl_min = 8,
	.pl1_max = 30,
	.pl2_max = 37
};
/*
 * MSI Stealth GS66 12UHS and MS-16V5 siblings (EC 16V5EMS1.*). Only the fan
 * count is a per-board fact now; control (profile/charge/fan curves) is enabled
 * generically by msi_control_supported() -- this notebook satisfies it, so no
 * force_control is needed (verified on 12UHS, EC 16V5EMS1.108). TDP left unset:
 * no validated PL1/PL2 limits for this board yet.
 */
static struct msi_wmi_platform_model model_16v5 = {
	.dual_fans = true,
};

static const struct dmi_system_id msi_models[] = {
	{
		.ident = "MSI Stealth GS66 12Ux (MS-16V5)",
		.matches = {
			DMI_MATCH(DMI_SYS_VENDOR, "Micro-Star International Co., Ltd."),
			DMI_MATCH(DMI_BOARD_NAME, "MS-16V5"),
		},
		.driver_data = &model_16v5,
	},
	{
		.ident = "MSI Claw (gen 1)",
		.matches = {
			DMI_MATCH(DMI_SYS_VENDOR, "Micro-Star International Co., Ltd."),
			DMI_MATCH(DMI_BOARD_NAME, "MS-1T41"),
		},
		.driver_data = &model_gen1,
	},
	{
		.ident = "MSI Claw AI+ 7",
		.matches = {
			DMI_MATCH(DMI_SYS_VENDOR, "Micro-Star International Co., Ltd."),
			DMI_MATCH(DMI_BOARD_NAME, "MS-1T42"),
		},
		.driver_data = &model_gen2,
	},
	{
		.ident = "MSI Claw AI+ 8",
		.matches = {
			DMI_MATCH(DMI_SYS_VENDOR, "Micro-Star International Co., Ltd."),
			DMI_MATCH(DMI_BOARD_NAME, "MS-1T52"),
		},
		.driver_data = &model_gen2,
	},
	{ },
};

/* Match by EC firmware ID prefix (EC RAM 0xA0.., e.g. "16V5EMS1" -> "16V5"). */
struct msi_wmi_platform_ec_model {
	const char *ec_id;
	struct msi_wmi_platform_model *model_sel;
};
static const struct msi_wmi_platform_ec_model msi_ec_models[] = {
	{ "16V5", &model_16v5 },	/* Stealth GS66 12Ux and MS-16V5 siblings */
	{ }
};

static int msi_wmi_platform_parse_buffer(union acpi_object *obj, u8 *output, size_t length)
{
	if (obj->type != ACPI_TYPE_BUFFER)
		return -ENOMSG;

	if (obj->buffer.length != length)
		return -EPROTO;

	if (!obj->buffer.pointer[0])
		return -EIO;

	memcpy(output, obj->buffer.pointer, obj->buffer.length);

	return 0;
}

static int msi_wmi_platform_query_unlocked(struct msi_wmi_platform_data *data,
				  enum msi_wmi_platform_method method, u8 *buffer,
				  size_t length)
{
	struct acpi_buffer out = { ACPI_ALLOCATE_BUFFER, NULL };
	struct acpi_buffer in = {
		.length = length,
		.pointer = buffer
	};
	union acpi_object *obj;
	acpi_status status;
	int ret;

	if (!length)
		return -EINVAL;

	status = wmidev_evaluate_method(data->wdev, 0x0, method, &in, &out);
	if (ACPI_FAILURE(status))
		return -EIO;

	obj = out.pointer;
	if (!obj)
		return -ENODATA;

	ret = msi_wmi_platform_parse_buffer(obj, buffer, length);
	kfree(obj);

	return ret;
}

static int msi_wmi_platform_query(struct msi_wmi_platform_data *data,
				  enum msi_wmi_platform_method method, u8 *buffer,
				  size_t length)
{
	/*
	 * The ACPI control method responsible for handling the WMI method calls
	 * is not thread-safe. Because of this we have to do the locking ourself.
	 */
	scoped_guard(mutex, &data->wmi_lock) {
		return msi_wmi_platform_query_unlocked(data, method, buffer, length);
	}
}

/*
 * Single-byte EC access via the address-parameterized Get_Data/Set_Data ABI
 * (buffer[0] = EC address, buffer[1] = value) -- the same bounded interface
 * MSI Center uses and the charge-threshold feature already relies on. Bounded
 * to one named register, so unlike the raw debugfs Get_EC/Set_EC it is not an
 * arbitrary-EC-access primitive and stays lockdown-friendly.
 */
static int msi_wmi_platform_ec_get(struct msi_wmi_platform_data *data, u8 addr, u8 *val)
{
	u8 buffer[32] = { addr };
	int ret;

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_DATA, buffer, sizeof(buffer));
	if (ret)
		return ret;

	*val = buffer[1];
	return 0;
}

static int msi_wmi_platform_ec_set(struct msi_wmi_platform_data *data, u8 addr, u8 val)
{
	u8 buffer[32] = { addr, val };

	return msi_wmi_platform_query(data, MSI_PLATFORM_SET_DATA, buffer, sizeof(buffer));
}

/* Atomic read-modify-write of a single EC-register bit (holds wmi_lock across both). */
static int msi_wmi_platform_ec_update_bit(struct msi_wmi_platform_data *data,
					  u8 addr, u8 bit, bool on)
{
	u8 rd[32] = { addr };
	u8 wr[32] = { 0 };
	int ret;

	guard(mutex)(&data->wmi_lock);

	ret = msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_GET_DATA, rd, sizeof(rd));
	if (ret)
		return ret;

	wr[0] = addr;
	wr[1] = on ? (rd[1] | BIT(bit)) : (rd[1] & ~BIT(bit));
	return msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_SET_DATA, wr, sizeof(wr));
}

static ssize_t msi_wmi_platform_fan_table_show(struct device *dev, struct device_attribute *attr,
					       char *buf)
{
	struct sensor_device_attribute_2 *sattr = to_sensor_dev_attr_2(attr);
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	u8 buffer[32] = { sattr->nr };
	u8 fan_percent;
	int ret;

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_FAN, buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	fan_percent = buffer[sattr->index + 1];
	if (fan_percent > 100)
		return -EIO;

	return sysfs_emit(buf, "%d\n", fixp_linear_interpolate(0, 0, 100, 255, fan_percent));
}

static ssize_t msi_wmi_platform_fan_table_store(struct device *dev, struct device_attribute *attr,
						const char *buf, size_t count)
{
	struct sensor_device_attribute_2 *sattr = to_sensor_dev_attr_2(attr);
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	u8 buffer[32] = { sattr->nr };
	long speed;
	int ret;

	ret = kstrtol(buf, 10, &speed);
	if (ret < 0)
		return ret;

	speed = clamp_val(speed, 0, 255);

	guard(mutex)(&data->wmi_lock);

	ret = msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_GET_FAN,
					      buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	buffer[0] = sattr->nr;
	buffer[sattr->index + 1] = fixp_linear_interpolate(0, 0, 255, 100, speed);

	ret = msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_SET_FAN,
					      buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	return count;
}

static ssize_t msi_wmi_platform_temp_table_show(struct device *dev, struct device_attribute *attr,
						char *buf)
{
	struct sensor_device_attribute_2 *sattr = to_sensor_dev_attr_2(attr);
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	u8 buffer[32] = { sattr->nr };
	u8 temp_c;
	int ret;

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_TEMPERATURE,
				     buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	temp_c = buffer[sattr->index + 1];

	return sysfs_emit(buf, "%d\n", temp_c);
}

static ssize_t msi_wmi_platform_temp_table_store(struct device *dev, struct device_attribute *attr,
						 const char *buf, size_t count)
{
	struct sensor_device_attribute_2 *sattr = to_sensor_dev_attr_2(attr);
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	u8 buffer[32] = { sattr->nr };
	long temp_c;
	int ret;

	ret = kstrtol(buf, 10, &temp_c);
	if (ret < 0)
		return ret;

	temp_c = clamp_val(temp_c, 0, 255);

	guard(mutex)(&data->wmi_lock);

	ret = msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_GET_TEMPERATURE,
					      buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	buffer[0] = sattr->nr;
	buffer[sattr->index + 1] = temp_c;

	ret = msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_SET_TEMPERATURE,
					      buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	return count;
}

static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point1_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_TEMP_TABLE, 0x0);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point2_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_TEMP_TABLE, 0x3);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point3_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_TEMP_TABLE, 0x4);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point4_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_TEMP_TABLE, 0x5);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point5_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_TEMP_TABLE, 0x6);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point6_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_TEMP_TABLE, 0x7);

static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point1_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_FAN_TABLE, 0x1);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point2_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_FAN_TABLE, 0x2);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point3_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_FAN_TABLE, 0x3);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point4_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_FAN_TABLE, 0x4);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point5_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_FAN_TABLE, 0x5);
static SENSOR_DEVICE_ATTR_2_RW(pwm1_auto_point6_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_CPU_FAN_TABLE, 0x6);

static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point1_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_TEMP_TABLE, 0x0);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point2_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_TEMP_TABLE, 0x3);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point3_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_TEMP_TABLE, 0x4);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point4_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_TEMP_TABLE, 0x5);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point5_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_TEMP_TABLE, 0x6);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point6_temp, msi_wmi_platform_temp_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_TEMP_TABLE, 0x7);

static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point1_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_FAN_TABLE, 0x1);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point2_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_FAN_TABLE, 0x2);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point3_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_FAN_TABLE, 0x3);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point4_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_FAN_TABLE, 0x4);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point5_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_FAN_TABLE, 0x5);
static SENSOR_DEVICE_ATTR_2_RW(pwm2_auto_point6_pwm, msi_wmi_platform_fan_table,
			       MSI_PLATFORM_FAN_SUBFEATURE_GPU_FAN_TABLE, 0x6);

static struct attribute *msi_wmi_platform_hwmon_attrs[] = {
	&sensor_dev_attr_pwm1_auto_point1_temp.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point2_temp.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point3_temp.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point4_temp.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point5_temp.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point6_temp.dev_attr.attr,

	&sensor_dev_attr_pwm1_auto_point1_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point2_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point3_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point4_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point5_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm1_auto_point6_pwm.dev_attr.attr,

	&sensor_dev_attr_pwm2_auto_point1_temp.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point2_temp.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point3_temp.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point4_temp.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point5_temp.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point6_temp.dev_attr.attr,

	&sensor_dev_attr_pwm2_auto_point1_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point2_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point3_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point4_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point5_pwm.dev_attr.attr,
	&sensor_dev_attr_pwm2_auto_point6_pwm.dev_attr.attr,
	NULL
};
ATTRIBUTE_GROUPS(msi_wmi_platform_hwmon);

/*
 * The four EC tables that make up a fan curve. The *_TEMP_TABLE subfeature ids
 * alias the *_FAN_TABLE ones (CPU 0x1, GPU 0x2) and are disambiguated only by
 * the method, so every table must carry its own method pair. Driving snapshot
 * and restore off this one list keeps them from diverging: a table added here
 * cannot be saved without also being restored.
 */
struct msi_ec_curve_table {
	const char *name;
	u8 get;			/* MSI_PLATFORM_GET_* */
	u8 set;			/* MSI_PLATFORM_SET_* */
	u8 subfeature;
	unsigned int offset;	/* into struct msi_wmi_platform_curves */
};

static const struct msi_ec_curve_table msi_ec_curve_tables[] = {
	{ "cpu_fan", MSI_PLATFORM_GET_FAN, MSI_PLATFORM_SET_FAN,
	  MSI_PLATFORM_FAN_SUBFEATURE_CPU_FAN_TABLE,
	  offsetof(struct msi_wmi_platform_curves, cpu_fan) },
	{ "gpu_fan", MSI_PLATFORM_GET_FAN, MSI_PLATFORM_SET_FAN,
	  MSI_PLATFORM_FAN_SUBFEATURE_GPU_FAN_TABLE,
	  offsetof(struct msi_wmi_platform_curves, gpu_fan) },
	{ "cpu_temp", MSI_PLATFORM_GET_TEMPERATURE, MSI_PLATFORM_SET_TEMPERATURE,
	  MSI_PLATFORM_FAN_SUBFEATURE_CPU_TEMP_TABLE,
	  offsetof(struct msi_wmi_platform_curves, cpu_temp) },
	{ "gpu_temp", MSI_PLATFORM_GET_TEMPERATURE, MSI_PLATFORM_SET_TEMPERATURE,
	  MSI_PLATFORM_FAN_SUBFEATURE_GPU_TEMP_TABLE,
	  offsetof(struct msi_wmi_platform_curves, gpu_temp) },
};

/*
 * Read every table of the live curve into @dst. Byte 0 of each buffer is the
 * subfeature selector on the way in and EC payload on the way out, so it is
 * re-asserted by msi_curves_restore() rather than stored. Caller holds wmi_lock.
 */
static int msi_curves_snapshot(struct msi_wmi_platform_data *data,
			       struct msi_wmi_platform_curves *dst)
{
	unsigned int i;
	int ret;
	u8 *slot;

	for (i = 0; i < ARRAY_SIZE(msi_ec_curve_tables); i++) {
		slot = (u8 *)dst + msi_ec_curve_tables[i].offset;
		slot[0] = msi_ec_curve_tables[i].subfeature;
		ret = msi_wmi_platform_query_unlocked(data, msi_ec_curve_tables[i].get,
						      slot, MSI_EC_CURVE_TABLE_SIZE);
		if (ret < 0) {
			dev_warn(&data->wdev->dev, "failed to read %s curve table: %d\n",
				 msi_ec_curve_tables[i].name, ret);
			return ret;
		}
	}

	return 0;
}

/* Write @src back to the EC, table by table. Caller holds wmi_lock. */
static int msi_curves_restore(struct msi_wmi_platform_data *data,
			      const struct msi_wmi_platform_curves *src)
{
	u8 buffer[MSI_EC_CURVE_TABLE_SIZE];
	unsigned int i;
	int ret;

	for (i = 0; i < ARRAY_SIZE(msi_ec_curve_tables); i++) {
		memcpy(buffer, (const u8 *)src + msi_ec_curve_tables[i].offset,
		       sizeof(buffer));
		buffer[0] = msi_ec_curve_tables[i].subfeature;
		ret = msi_wmi_platform_query_unlocked(data, msi_ec_curve_tables[i].set,
						      buffer, sizeof(buffer));
		if (ret < 0) {
			dev_warn(&data->wdev->dev, "failed to write %s curve table: %d\n",
				 msi_ec_curve_tables[i].name, ret);
			return ret;
		}
	}

	return 0;
}

static int msi_wmi_platform_curves_save(struct msi_wmi_platform_data *data)
{
	return msi_curves_snapshot(data, &data->factory_curves);
}

static int msi_wmi_platform_curves_load(struct msi_wmi_platform_data *data)
{
	return msi_curves_restore(data, &data->factory_curves);
}

/*
 * Read-modify-write the flags byte of a Get/Set_AP subfeature. Byte 0 is the
 * subfeature selector going in and EC payload coming out, so it is set right
 * before each call. Caller holds wmi_lock.
 */
static int msi_ap_update(struct msi_wmi_platform_data *data, u8 subfeature,
			 u8 mask, bool set)
{
	u8 buffer[32] = { };
	int ret;

	buffer[0] = subfeature;
	ret = msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_GET_AP, buffer,
					      sizeof(buffer));
	if (ret < 0)
		return ret;

	if (set)
		buffer[MSI_PLATFORM_AP_FAN_FLAGS_OFFSET] |= mask;
	else
		buffer[MSI_PLATFORM_AP_FAN_FLAGS_OFFSET] &= ~mask;

	buffer[0] = subfeature;
	return msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_SET_AP, buffer,
					       sizeof(buffer));
}


static umode_t msi_wmi_platform_is_visible(const void *drvdata, enum hwmon_sensor_types type,
					   u32 attr, int channel)
{
	const struct msi_wmi_platform_data *data = drvdata;

	/* Fan (pwm) control is exposed only on boards where it is validated. */
	if (type == hwmon_pwm && attr == hwmon_pwm_enable)
		return msi_feature_enabled(data, MSI_FEAT_FAN_CURVES) ? 0644 : 0;

	return 0444;
}

static int msi_wmi_platform_read(struct device *dev, enum hwmon_sensor_types type, u32 attr,
				 int channel, long *val)
{
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	u8 buffer[32] = { 0 };
	u16 value;
	u8 flags;
	int ret;

	switch (type) {
	case hwmon_fan:
		switch (attr) {
		case hwmon_fan_input:
			buffer[0] = MSI_PLATFORM_FAN_SUBFEATURE_FAN_SPEED;
			ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_FAN, buffer,
						     sizeof(buffer));
			if (ret < 0)
				return ret;

			value = get_unaligned_be16(&buffer[channel * 2 + 1]);
			if (!value)
				*val = 0;
			else
				*val = 480000 / value;

			return 0;
		default:
			return -EOPNOTSUPP;
		}
	case hwmon_pwm:
		switch (attr) {
		case hwmon_pwm_enable:
			buffer[0] = MSI_PLATFORM_AP_SUBFEATURE_FAN_MODE;
			ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_AP, buffer,
						     sizeof(buffer));
			if (ret < 0)
				return ret;

			flags = buffer[MSI_PLATFORM_AP_FAN_FLAGS_OFFSET];
			if (flags & MSI_PLATFORM_AP_ENABLE_FAN_TABLES)
				*val = 1;
			else
				*val = 2;

			return 0;
		default:
			return -EOPNOTSUPP;
		}
	default:
		return -EOPNOTSUPP;
	}
}

static int msi_wmi_platform_write(struct device *dev, enum hwmon_sensor_types type, u32 attr,
				  int channel, long val)
{
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	int ret;

	switch (type) {
	case hwmon_pwm:
		switch (attr) {
		case hwmon_pwm_enable:
			if (val != 1 && val != 2)
				return -EINVAL;

			guard(mutex)(&data->wmi_lock);

			ret = msi_ap_update(data, MSI_PLATFORM_AP_SUBFEATURE_FAN_MODE,
					    MSI_PLATFORM_AP_ENABLE_FAN_TABLES, val == 1);
			if (ret < 0)
				return ret;

			if (val == 2 && msi_feature_enabled(data, MSI_FEAT_FAN_CURVES)) {
				ret = msi_wmi_platform_curves_load(data);
				if (ret < 0)
					return ret;
			}

			return 0;
		default:
			return -EOPNOTSUPP;
		}
	default:
		return -EOPNOTSUPP;
	}
}

static const struct hwmon_ops msi_wmi_platform_ops = {
	.is_visible = msi_wmi_platform_is_visible,
	.read = msi_wmi_platform_read,
	.write = msi_wmi_platform_write,
};

static const struct hwmon_channel_info * const msi_wmi_platform_info[] = {
	HWMON_CHANNEL_INFO(fan,
			   HWMON_F_INPUT,
			   HWMON_F_INPUT,
			   HWMON_F_INPUT,
			   HWMON_F_INPUT
			   ),
	HWMON_CHANNEL_INFO(pwm,
			   HWMON_PWM_ENABLE,
			   HWMON_PWM_ENABLE
			   ),
	NULL
};

static const struct hwmon_chip_info msi_wmi_platform_chip_info = {
	.ops = &msi_wmi_platform_ops,
	.info = msi_wmi_platform_info,
};

static const struct hwmon_channel_info * const msi_wmi_platform_info_dual[] = {
	HWMON_CHANNEL_INFO(fan,
			   HWMON_F_INPUT,
			   HWMON_F_INPUT
			   ),
	HWMON_CHANNEL_INFO(pwm,
			   HWMON_PWM_ENABLE,
			   HWMON_PWM_ENABLE
			   ),
	NULL
};

static const struct hwmon_chip_info msi_wmi_platform_chip_info_dual = {
	.ops = &msi_wmi_platform_ops,
	.info = msi_wmi_platform_info_dual,
};

static int msi_wmi_platform_profile_probe(void *drvdata, unsigned long *choices)
{
	set_bit(PLATFORM_PROFILE_LOW_POWER, choices);
	set_bit(PLATFORM_PROFILE_BALANCED, choices);
	set_bit(PLATFORM_PROFILE_BALANCED_PERFORMANCE, choices);
	set_bit(PLATFORM_PROFILE_PERFORMANCE, choices);
	return 0;
}

static int msi_wmi_platform_profile_read(struct msi_wmi_platform_data *data,
					 enum platform_profile_option *profile)
{
	u8 buffer[32] = { };
	int ret;

	buffer[0] = MSI_PLATFORM_SHIFT_ADDR;

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_DATA, buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	if (buffer[0] != 1)
		return -EINVAL;

	switch (buffer[1]) {
	case MSI_PLATFORM_SHIFT_SPORT:
		*profile = PLATFORM_PROFILE_PERFORMANCE;
		return 0;
	case MSI_PLATFORM_SHIFT_COMFORT:
		*profile = PLATFORM_PROFILE_BALANCED_PERFORMANCE;
		return 0;
	case MSI_PLATFORM_SHIFT_GREEN:
		*profile = PLATFORM_PROFILE_BALANCED;
		return 0;
	case MSI_PLATFORM_SHIFT_ECO:
		*profile = PLATFORM_PROFILE_LOW_POWER;
		return 0;
	case MSI_PLATFORM_SHIFT_USER:
		*profile = PLATFORM_PROFILE_CUSTOM;
		return 0;
	default:
		return -EINVAL;
	}
}

static int msi_wmi_platform_profile_get(struct device *dev,
					enum platform_profile_option *profile)
{
	return msi_wmi_platform_profile_read(dev_get_drvdata(dev), profile);
}

static int msi_wmi_platform_profile_apply(struct msi_wmi_platform_data *data,
					  enum platform_profile_option profile)
{
	u8 buffer[32] = { };

	buffer[0] = MSI_PLATFORM_SHIFT_ADDR;

	switch (profile) {
	case PLATFORM_PROFILE_PERFORMANCE:
		buffer[1] = MSI_PLATFORM_SHIFT_SPORT;
		break;
	case PLATFORM_PROFILE_BALANCED_PERFORMANCE:
		buffer[1] = MSI_PLATFORM_SHIFT_COMFORT;
		break;
	case PLATFORM_PROFILE_BALANCED:
		buffer[1] = MSI_PLATFORM_SHIFT_GREEN;
		break;
	case PLATFORM_PROFILE_LOW_POWER:
		buffer[1] = MSI_PLATFORM_SHIFT_ECO;
		break;
	case PLATFORM_PROFILE_CUSTOM:
		buffer[1] = MSI_PLATFORM_SHIFT_USER;
		break;
	default:
		return -EINVAL;
	}

	return msi_wmi_platform_query(data, MSI_PLATFORM_SET_DATA, buffer, sizeof(buffer));
}

static int msi_wmi_platform_profile_set(struct device *dev,
					enum platform_profile_option profile)
{
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	int ret;

	ret = msi_wmi_platform_profile_apply(data, profile);
	if (ret < 0)
		return ret;

	/* Cache so we can re-apply after suspend (the EC resets shift mode on resume). */
	data->cur_profile = profile;
	return 0;
}

static const struct platform_profile_ops msi_wmi_platform_profile_ops = {
	.probe = msi_wmi_platform_profile_probe,
	.profile_get = msi_wmi_platform_profile_get,
	.profile_set = msi_wmi_platform_profile_set,
};

/* Firmware Attributes setup */
static int data_get_addr(struct msi_wmi_platform_data *data,
			 const enum msi_fw_attr_id id)
{
	switch (id) {
	case MSI_ATTR_PPT_PL1_SPL:
		return MSI_PLATFORM_PL1_ADDR;
	case MSI_ATTR_PPT_PL2_SPPT:
		return MSI_PLATFORM_PL2_ADDR;
	default:
		pr_warn("Invalid attribute id %d\n", id);
		return -EINVAL;
	}
}

static ssize_t data_set_value(struct msi_wmi_platform_data *data,
			      struct msi_fw_attr *fw_attr, const char *buf,
			      size_t count)
{
	u8 buffer[32] = { 0 };
	int ret, fwid;
	u32 value;

	fwid = data_get_addr(data, fw_attr->fw_attr_id);
	if (fwid < 0)
		return fwid;

	ret = kstrtou32(buf, 10, &value);
	if (ret)
		return ret;

	if (fw_attr->min >= 0 && value < fw_attr->min)
		return -EINVAL;
	if (fw_attr->max >= 0 && value > fw_attr->max)
		return -EINVAL;

	buffer[0] = fwid;
	put_unaligned_le32(value, &buffer[1]);

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_SET_DATA, buffer, sizeof(buffer));
	if (ret) {
		pr_warn("Failed to set_data with id %d: %d\n",
			fw_attr->fw_attr_id, ret);
		return ret;
	}

	return count;
}

static int data_get_value(struct msi_wmi_platform_data *data,
			  struct msi_fw_attr *fw_attr, char *buf)
{
	u8 buffer[32] = { 0 };
	u32 value;
	int ret, addr;

	addr = data_get_addr(data, fw_attr->fw_attr_id);
	if (addr < 0)
		return addr;

	buffer[0] = addr;

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_DATA, buffer, sizeof(buffer));
	if (ret) {
		pr_warn("Failed to show set_data for id %d: %d\n",
			fw_attr->fw_attr_id, ret);
		return ret;
	}

	value = get_unaligned_le32(&buffer[1]);

	return sysfs_emit(buf, "%d\n", value);
}

static ssize_t display_name_language_code_show(struct kobject *kobj, struct kobj_attribute *attr,
					       char *buf)
{
	return sysfs_emit(buf, "%s\n", MSI_ATTR_LANGUAGE_CODE);
}

static struct kobj_attribute fw_attr_display_name_language_code =
	__ATTR_RO(display_name_language_code);

static ssize_t scalar_increment_show(struct kobject *kobj,
					       struct kobj_attribute *attr,
					       char *buf)
{
	return sysfs_emit(buf, "1\n");
}

static struct kobj_attribute fw_attr_scalar_increment =
	__ATTR_RO(scalar_increment);

static ssize_t pending_reboot_show(struct kobject *kobj,
				     struct kobj_attribute *attr, char *buf)
{
	return sysfs_emit(buf, "0\n");
}

static struct kobj_attribute fw_attr_pending_reboot = __ATTR_RO(pending_reboot);

static ssize_t display_name_show(struct kobject *kobj, struct kobj_attribute *attr, char *buf)
{
	struct msi_fw_attr *fw_attr =
		container_of(attr, struct msi_fw_attr, display_name);

	return sysfs_emit(buf, "%s\n", msi_fw_attr_desc[fw_attr->fw_attr_id]);
}

static ssize_t current_value_show(struct kobject *kobj, struct kobj_attribute *attr, char *buf)
{
	struct msi_fw_attr *fw_attr =
		container_of(attr, struct msi_fw_attr, current_value);

	return fw_attr->get_value(fw_attr->data, fw_attr, buf);
}

static ssize_t current_value_store(struct kobject *kobj, struct kobj_attribute *attr,
				   const char *buf, size_t count)
{
	struct msi_fw_attr *fw_attr =
		container_of(attr, struct msi_fw_attr, current_value);

	return fw_attr->set_value(fw_attr->data, fw_attr, buf, count);
}

static ssize_t type_show(struct kobject *kobj, struct kobj_attribute *attr,
			 char *buf)
{
	return sysfs_emit(buf, "integer\n");
}

static struct kobj_attribute fw_attr_type_int = {
	.attr = { .name = "type", .mode = 0444 },
	.show = type_show,
};

static ssize_t min_value_show(struct kobject *kobj, struct kobj_attribute *attr,
			      char *buf)
{
	struct msi_fw_attr *fw_attr =
		container_of(attr, struct msi_fw_attr, min_value);

	return sysfs_emit(buf, "%d\n", fw_attr->min);
}

static ssize_t max_value_show(struct kobject *kobj, struct kobj_attribute *attr,
			      char *buf)
{
	struct msi_fw_attr *fw_attr =
		container_of(attr, struct msi_fw_attr, max_value);

	return sysfs_emit(buf, "%d\n", fw_attr->max);
}

#define FW_ATTR_ENUM_MAX_ATTRS  7

static int
msi_fw_attr_init(struct msi_wmi_platform_data *data,
		 const enum msi_fw_attr_id fw_attr_id,
		 struct kobj_attribute *fw_attr_type, const s32 min,
		 const s32 max,
		 int (*get_value)(struct msi_wmi_platform_data *data,
				  struct msi_fw_attr *fw_attr, char *buf),
		 ssize_t (*set_value)(struct msi_wmi_platform_data *data,
				      struct msi_fw_attr *fw_attr,
				      const char *buf, size_t count))
{
	struct msi_fw_attr *fw_attr;
	struct attribute **attrs;
	int idx = 0;

	fw_attr = devm_kzalloc(&data->wdev->dev, sizeof(*fw_attr), GFP_KERNEL);
	if (!fw_attr)
		return -ENOMEM;

	attrs = devm_kcalloc(&data->wdev->dev, FW_ATTR_ENUM_MAX_ATTRS + 1,
			     sizeof(*attrs), GFP_KERNEL);
	if (!attrs)
		return -ENOMEM;

	fw_attr->data = data;
	fw_attr->fw_attr_id = fw_attr_id;
	fw_attr->attr_group.name = msi_fw_attr_name[fw_attr_id];
	fw_attr->attr_group.attrs = attrs;
	fw_attr->get_value = get_value;
	fw_attr->set_value = set_value;

	attrs[idx++] = &fw_attr_type->attr;
	if (fw_attr_type == &fw_attr_type_int)
		attrs[idx++] = &fw_attr_scalar_increment.attr;
	attrs[idx++] = &fw_attr_display_name_language_code.attr;

	sysfs_attr_init(&fw_attr->display_name.attr);
	fw_attr->display_name.attr.name = "display_name";
	fw_attr->display_name.attr.mode = 0444;
	fw_attr->display_name.show = display_name_show;
	attrs[idx++] = &fw_attr->display_name.attr;

	sysfs_attr_init(&fw_attr->current_value.attr);
	fw_attr->current_value.attr.name = "current_value";
	fw_attr->current_value.attr.mode = 0644;
	fw_attr->current_value.show = current_value_show;
	fw_attr->current_value.store = current_value_store;
	attrs[idx++] = &fw_attr->current_value.attr;

	if (min >= 0) {
		fw_attr->min = min;
		sysfs_attr_init(&fw_attr->min_value.attr);
		fw_attr->min_value.attr.name = "min_value";
		fw_attr->min_value.attr.mode = 0444;
		fw_attr->min_value.show = min_value_show;
		attrs[idx++] = &fw_attr->min_value.attr;
	} else {
		fw_attr->min = -1;
	}

	if (max >= 0) {
		fw_attr->max = max;
		sysfs_attr_init(&fw_attr->max_value.attr);
		fw_attr->max_value.attr.name = "max_value";
		fw_attr->max_value.attr.mode = 0444;
		fw_attr->max_value.show = max_value_show;
		attrs[idx++] = &fw_attr->max_value.attr;
	} else {
		fw_attr->max = -1;
	}

	attrs[idx] = NULL;
	return sysfs_create_group(&data->fw_attrs_kset->kobj, &fw_attr->attr_group);
}

static void msi_kset_unregister(void *data)
{
	struct kset *kset = data;

	sysfs_remove_file(&kset->kobj, &fw_attr_pending_reboot.attr);
	kset_unregister(kset);
}

static void msi_fw_attrs_dev_unregister(void *data)
{
	struct device *fw_attrs_dev = data;

	device_unregister(fw_attrs_dev);
}

static int msi_wmi_fw_attrs_init(struct msi_wmi_platform_data *data)
{
	int err;

	data->fw_attrs_dev = device_create(&firmware_attributes_class, NULL, MKDEV(0, 0),
						 NULL, "%s", DRIVER_NAME);
	if (IS_ERR(data->fw_attrs_dev))
		return PTR_ERR(data->fw_attrs_dev);

	err = devm_add_action_or_reset(&data->wdev->dev,
				       msi_fw_attrs_dev_unregister,
				       data->fw_attrs_dev);
	if (err)
		return err;

	data->fw_attrs_kset = kset_create_and_add("attributes", NULL,
						  &data->fw_attrs_dev->kobj);
	if (!data->fw_attrs_kset)
		return -ENOMEM;

	err = sysfs_create_file(&data->fw_attrs_kset->kobj,
				&fw_attr_pending_reboot.attr);
	if (err) {
		kset_unregister(data->fw_attrs_kset);
		return err;
	}

	err = devm_add_action_or_reset(&data->wdev->dev, msi_kset_unregister,
				       data->fw_attrs_kset);
	if (err)
		return err;

	if (data->model->pl1_max) {
		err = msi_fw_attr_init(data, MSI_ATTR_PPT_PL1_SPL,
					&fw_attr_type_int, data->model->pl_min,
					data->model->pl1_max, &data_get_value,
					&data_set_value);
		if (err)
			return err;
	}

	if (data->model->pl2_max) {
		err = msi_fw_attr_init(data, MSI_ATTR_PPT_PL2_SPPT,
				       &fw_attr_type_int, data->model->pl_min,
				       data->model->pl2_max, &data_get_value,
				       &data_set_value);
		if (err)
			return err;
	}

	return 0;
}

static int msi_platform_psy_ext_get_prop(struct power_supply *psy,
					 const struct power_supply_ext *ext,
					 void *data,
					 enum power_supply_property psp,
					 union power_supply_propval *val)
{
	struct msi_wmi_platform_data *msi = data;
	u8 buffer[32] = { 0 };
	int ret;

	switch (psp) {
	case POWER_SUPPLY_PROP_CHARGE_CONTROL_END_THRESHOLD:
		buffer[0] = MSI_PLATFORM_BAT_ADDR;
		ret = msi_wmi_platform_query(msi, MSI_PLATFORM_GET_DATA,
					     buffer, sizeof(buffer));
		if (ret)
			return ret;

		val->intval = buffer[1] & ~BIT(7);
		if (val->intval > 100)
			return -EINVAL;

		return 0;
	default:
		return -EINVAL;
	}
}

static int msi_platform_psy_ext_set_prop(struct power_supply *psy,
					 const struct power_supply_ext *ext,
					 void *data,
					 enum power_supply_property psp,
					 const union power_supply_propval *val)
{
	struct msi_wmi_platform_data *msi = data;
	u8 buffer[32] = { 0 };

	switch (psp) {
	case POWER_SUPPLY_PROP_CHARGE_CONTROL_END_THRESHOLD:
		if (val->intval > 100)
			return -EINVAL;
		buffer[0] = MSI_PLATFORM_BAT_ADDR;
		buffer[1] = val->intval | BIT(7);
		return msi_wmi_platform_query(msi, MSI_PLATFORM_SET_DATA,
					      buffer, sizeof(buffer));
	default:
		return -EINVAL;
	}
}

static int
msi_platform_psy_prop_is_writeable(struct power_supply *psy,
				   const struct power_supply_ext *ext,
				   void *data, enum power_supply_property psp)
{
	return true;
}

static const enum power_supply_property oxp_psy_ext_props[] = {
	POWER_SUPPLY_PROP_CHARGE_CONTROL_END_THRESHOLD,
};

static const struct power_supply_ext msi_platform_psy_ext = {
	.name			= "msi-platform-charge-control",
	.properties		= oxp_psy_ext_props,
	.num_properties		= ARRAY_SIZE(oxp_psy_ext_props),
	.get_property		= msi_platform_psy_ext_get_prop,
	.set_property		= msi_platform_psy_ext_set_prop,
	.property_is_writeable	= msi_platform_psy_prop_is_writeable,
};

static int msi_wmi_platform_battery_add(struct power_supply *battery,
					struct acpi_battery_hook *hook)
{
	struct msi_wmi_platform_data *data =
		container_of(hook, struct msi_wmi_platform_data, battery_hook);

	return power_supply_register_extension(battery, &msi_platform_psy_ext,
					       &data->wdev->dev, data);
}

static int msi_wmi_platform_battery_remove(struct power_supply *battery,
					   struct acpi_battery_hook *hook)
{
	power_supply_unregister_extension(battery, &msi_platform_psy_ext);
	return 0;
}

static ssize_t msi_wmi_platform_debugfs_write(struct file *fp, const char __user *input,
					      size_t length, loff_t *offset)
{
	struct seq_file *seq = fp->private_data;
	struct msi_wmi_platform_debugfs_data *data = seq->private;
	u8 payload[32] = { };
	ssize_t ret;

	/*
	 * Writing a command here invokes the selected WMI method, including
	 * Set_EC() and friends -- arbitrary EC / hardware-register writes,
	 * functionally equivalent to /dev/mem access. Refuse the debug interface
	 * under kernel lockdown (e.g. Secure Boot) so it cannot be used to bypass
	 * integrity protections.
	 */
	ret = security_locked_down(LOCKDOWN_DEV_MEM);
	if (ret)
		return ret;

	/* Do not allow partial writes */
	if (*offset != 0)
		return -EINVAL;

	/* Do not allow incomplete command buffers */
	if (length != data->length)
		return -EINVAL;

	ret = simple_write_to_buffer(payload, sizeof(payload), offset, input, length);
	if (ret < 0)
		return ret;

	down_write(&data->buffer_lock);
	memcpy(data->buffer, payload, data->length);
	ret = msi_wmi_platform_query(data->data, data->method, data->buffer,
				     data->length);
	up_write(&data->buffer_lock);

	if (ret < 0)
		return ret;

	return length;
}

static int msi_wmi_platform_debugfs_show(struct seq_file *seq, void *p)
{
	struct msi_wmi_platform_debugfs_data *data = seq->private;
	int ret;

	down_read(&data->buffer_lock);
	ret = seq_write(seq, data->buffer, data->length);
	up_read(&data->buffer_lock);

	return ret;
}

static int msi_wmi_platform_debugfs_open(struct inode *inode, struct file *fp)
{
	struct msi_wmi_platform_debugfs_data *data = inode->i_private;

	/* The seq_file uses the last byte of the buffer for detecting buffer overflows */
	return single_open_size(fp, msi_wmi_platform_debugfs_show, data, data->length + 1);
}

static const struct file_operations msi_wmi_platform_debugfs_fops = {
	.owner = THIS_MODULE,
	.open = msi_wmi_platform_debugfs_open,
	.read = seq_read,
	.write = msi_wmi_platform_debugfs_write,
	.llseek = seq_lseek,
	.release = single_release,
};

static void msi_wmi_platform_debugfs_remove(void *data)
{
	struct dentry *dir = data;

	debugfs_remove_recursive(dir);
}

static void msi_wmi_platform_debugfs_add(struct msi_wmi_platform_data *drvdata, struct dentry *dir,
					 const char *name, enum msi_wmi_platform_method method)
{
	struct msi_wmi_platform_debugfs_data *data;
	struct dentry *entry;

	data = devm_kzalloc(&drvdata->wdev->dev, sizeof(*data), GFP_KERNEL);
	if (!data)
		return;

	data->data = drvdata;
	data->method = method;
	init_rwsem(&data->buffer_lock);

	/* The ACPI firmware for now always requires a 32 byte input buffer due to
	 * a peculiarity in how Windows handles the CreateByteField() ACPI operator.
	 */
	data->length = 32;

	entry = debugfs_create_file(name, 0600, dir, data, &msi_wmi_platform_debugfs_fops);
	if (IS_ERR(entry))
		devm_kfree(&drvdata->wdev->dev, data);
}

static void msi_wmi_platform_debugfs_init(struct msi_wmi_platform_data *data)
{
	struct dentry *dir;
	char dir_name[64];
	int ret, method;

	scnprintf(dir_name, ARRAY_SIZE(dir_name), "%s-%s", DRIVER_NAME, dev_name(&data->wdev->dev));

	dir = debugfs_create_dir(dir_name, NULL);
	if (IS_ERR(dir))
		return;

	ret = devm_add_action_or_reset(&data->wdev->dev, msi_wmi_platform_debugfs_remove, dir);
	if (ret < 0)
		return;

	for (method = MSI_PLATFORM_GET_PACKAGE; method <= MSI_PLATFORM_GET_WMI; method++)
		msi_wmi_platform_debugfs_add(data, dir, msi_wmi_platform_debugfs_names[method - 1],
					     method);
}

static int msi_wmi_platform_hwmon_init(struct msi_wmi_platform_data *data)
{
	const struct attribute_group **groups = NULL;
	struct device *hdev;

	/* Expose the pwm auto-point curve attributes only with fan control. */
	if (msi_feature_enabled(data, MSI_FEAT_FAN_CURVES))
		groups = msi_wmi_platform_hwmon_groups;

	hdev = devm_hwmon_device_register_with_info(
		&data->wdev->dev, "msi_wmi_platform", data,
		data->model->dual_fans ? &msi_wmi_platform_chip_info_dual :
					&msi_wmi_platform_chip_info,
		groups);

	return PTR_ERR_OR_ZERO(hdev);
}

static int msi_wmi_platform_ec_init(struct msi_wmi_platform_data *data)
{
	u8 buffer[32] = { 0 };
	u8 flags;
	int ret;

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_EC, buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	flags = buffer[MSI_PLATFORM_EC_FLAGS_OFFSET];

	dev_dbg(&data->wdev->dev, "EC RAM version %lu.%lu\n",
		FIELD_GET(MSI_PLATFORM_EC_MAJOR_MASK, flags),
		FIELD_GET(MSI_PLATFORM_EC_MINOR_MASK, flags));
	dev_dbg(&data->wdev->dev, "EC firmware version %.28s\n",
		&buffer[MSI_PLATFORM_EC_VERSION_OFFSET]);

	data->caps.is_tigerlake = flags & MSI_PLATFORM_EC_IS_TIGERLAKE;

	if (!(flags & MSI_PLATFORM_EC_IS_TIGERLAKE)) {
		if (!force)
			return -ENODEV;

		dev_warn(&data->wdev->dev, "Loading on a non-Tigerlake platform\n");
	}

	return 0;
}

static int msi_wmi_platform_init(struct msi_wmi_platform_data *data)
{
	u8 buffer[32] = { 0 };
	int ret;

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_WMI, buffer, sizeof(buffer));
	if (ret < 0)
		return ret;

	dev_dbg(&data->wdev->dev, "WMI interface version %u.%u\n",
		buffer[MSI_PLATFORM_WMI_MAJOR_OFFSET],
		buffer[MSI_PLATFORM_WMI_MINOR_OFFSET]);

	data->caps.wmi_major = buffer[MSI_PLATFORM_WMI_MAJOR_OFFSET];
	data->caps.wmi_valid = true;

	if (buffer[MSI_PLATFORM_WMI_MAJOR_OFFSET] != MSI_WMI_PLATFORM_INTERFACE_VERSION) {
		if (!force)
			return -ENODEV;

		dev_warn(&data->wdev->dev,
			 "Loading despite unsupported WMI interface version (%u.%u)\n",
			 buffer[MSI_PLATFORM_WMI_MAJOR_OFFSET],
			 buffer[MSI_PLATFORM_WMI_MINOR_OFFSET]);
	}

	return 0;
}

static int msi_wmi_platform_profile_setup(struct msi_wmi_platform_data *data)
{
	if (!msi_feature_enabled(data, MSI_FEAT_PROFILE))
		return 0;

	data->ppdev = devm_platform_profile_register(
		&data->wdev->dev, "msi-wmi-platform", data,
		&msi_wmi_platform_profile_ops);

	return PTR_ERR_OR_ZERO(data->ppdev);
}

/* Read the 4-char EC firmware ID prefix and return the matching model, or NULL. */
static struct msi_wmi_platform_model *
msi_wmi_platform_match_ec_id(struct msi_wmi_platform_data *data)
{
	const struct msi_wmi_platform_ec_model *e;
	char id[MSI_PLATFORM_ECID_LEN + 1] = { };
	u8 buffer[32];
	int i, ret;

	for (i = 0; i < MSI_PLATFORM_ECID_LEN; i++) {
		memset(buffer, 0, sizeof(buffer));
		buffer[0] = MSI_PLATFORM_ECID_ADDR + i;
		ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_DATA, buffer, sizeof(buffer));
		if (ret < 0 || buffer[0] != 1)
			return NULL;
		id[i] = buffer[1];
	}

	dev_info(&data->wdev->dev, "EC firmware ID prefix \"%s\"\n", id);

	for (e = msi_ec_models; e->ec_id; e++)
		if (!strncmp(id, e->ec_id, MSI_PLATFORM_ECID_LEN))
			return e->model_sel;

	return NULL;
}

/*
 * Log the Get_Device(0x01) hardware-presence bitmap. Non-fatal. The bitmap
 * advertises read-only presence features (per MSI Center: Data[1] bit1=webcam,
 * bit4=panel-OD; Data[2] bit3=backlight, bit6=HSR). Logged, not cached: the
 * driver does not consume it yet, but reports from unrecognized boards need it
 * to cross-reference the decode on real hardware.
 */
static void msi_wmi_platform_presence_log(struct msi_wmi_platform_data *data)
{
	u8 buffer[32] = { MSI_PLATFORM_DEVICE_SUBFEATURE_PRESENCE };
	int ret;

	ret = msi_wmi_platform_query(data, MSI_PLATFORM_GET_DEVICE, buffer, sizeof(buffer));
	if (ret < 0 || buffer[0] != 1)
		return;

	/* MSI numbers Data[k] == buffer[k+1]; SupportedWebCam = Data[1].1 = buffer[2].1 */
	data->caps.webcam = buffer[2] & BIT(1);

	dev_info(&data->wdev->dev,
		 "Get_Device(0x01) presence bitmap: %02x %02x %02x %02x\n",
		 buffer[1], buffer[2], buffer[3], buffer[4]);
}

/* ---- feature descriptors ------------------------------------------------- */

static int msi_feat_hwmon_detect(struct msi_wmi_platform_data *data)
{
	return 1;	/* fan/temp sensors are always attempted */
}

static int msi_feat_profile_detect(struct msi_wmi_platform_data *data)
{
	return msi_control_supported(data);
}

static int msi_feat_profile_setup(struct msi_wmi_platform_data *data)
{
	int ret = msi_wmi_platform_profile_setup(data);

	if (ret < 0)
		return ret;
	/* Seed the cached profile from current EC state for resume re-apply. */
	msi_wmi_platform_profile_read(data, &data->cur_profile);
	return 0;
}

static int msi_feat_profile_resume(struct msi_wmi_platform_data *data)
{
	int ret;

	ret = msi_wmi_platform_profile_apply(data, data->cur_profile);
	if (ret < 0)
		dev_warn(&data->wdev->dev, "failed to re-apply platform profile %d: %d\n",
			 data->cur_profile, ret);

	return ret;
}

static int msi_feat_charge_detect(struct msi_wmi_platform_data *data)
{
	return msi_control_supported(data);
}

static int msi_feat_charge_setup(struct msi_wmi_platform_data *data)
{
	data->battery_hook.name = "MSI Battery";
	data->battery_hook.add_battery = msi_wmi_platform_battery_add;
	data->battery_hook.remove_battery = msi_wmi_platform_battery_remove;
	battery_hook_register(&data->battery_hook);
	return 0;
}

static void msi_feat_charge_remove(struct msi_wmi_platform_data *data)
{
	battery_hook_unregister(&data->battery_hook);
}

static int msi_feat_fan_curves_detect(struct msi_wmi_platform_data *data)
{
	return msi_control_supported(data);
}

static int msi_feat_fan_curves_setup(struct msi_wmi_platform_data *data)
{
	guard(mutex)(&data->wmi_lock);
	/*
	 * Best-effort factory-curve snapshot for restore-on-unload. A failure must
	 * not disable fan control or leave a partial snapshot behind: only mark it
	 * restorable once the full snapshot succeeded, and always keep the feature.
	 */
	if (!msi_wmi_platform_curves_save(data))
		data->curves_saved = true;
	return 0;
}

static void msi_feat_fan_curves_remove(struct msi_wmi_platform_data *data)
{
	if (!data->curves_saved)
		return;
	guard(mutex)(&data->wmi_lock);
	msi_wmi_platform_curves_load(data);
}

/*
 * Snapshot the fan state before suspend. Deep S3 / hibernate reset the EC's fan
 * mode and curve tables (s2idle keeps them); cache what to restore on resume.
 */
static int msi_feat_fan_curves_suspend(struct msi_wmi_platform_data *data)
{
	u8 buffer[MSI_EC_CURVE_TABLE_SIZE] = { };
	int ret;

	guard(mutex)(&data->wmi_lock);

	/*
	 * Only mark the snapshot restorable once every read succeeded: resume
	 * must never enable fan tables that were snapshotted incompletely.
	 */
	data->fan_tables_enabled = false;

	buffer[0] = MSI_PLATFORM_AP_SUBFEATURE_FAN_MODE;
	ret = msi_wmi_platform_query_unlocked(data, MSI_PLATFORM_GET_AP, buffer,
					      sizeof(buffer));
	if (ret < 0) {
		dev_warn(&data->wdev->dev, "failed to read fan mode: %d\n", ret);
		return ret;
	}
	if (!(buffer[MSI_PLATFORM_AP_FAN_FLAGS_OFFSET] & MSI_PLATFORM_AP_ENABLE_FAN_TABLES))
		return 0;

	ret = msi_curves_snapshot(data, &data->saved_curves);
	if (ret < 0)
		return ret;

	data->fan_tables_enabled = true;
	return 0;
}

static int msi_feat_fan_curves_resume(struct msi_wmi_platform_data *data)
{
	int ret, err;

	if (!data->fan_tables_enabled)
		return 0;

	guard(mutex)(&data->wmi_lock);

	/*
	 * Best effort, as before: re-enable the fan tables even if a curve
	 * table failed to restore. msi_curves_restore() names the table.
	 */
	ret = msi_curves_restore(data, &data->saved_curves);

	err = msi_ap_update(data, MSI_PLATFORM_AP_SUBFEATURE_FAN_MODE,
			    MSI_PLATFORM_AP_ENABLE_FAN_TABLES, true);
	if (err < 0) {
		dev_warn(&data->wdev->dev, "failed to re-enable fan tables: %d\n", err);
		if (!ret)
			ret = err;
	}

	return ret;
}

/*
 * Status / USB / keyboard LEDs. Each maps to one EC register bit (or, for the
 * USB backlight, a whole 0..255 brightness byte). Driven through the bounded
 * Get_Data/Set_Data ABI. NOTE: the exact bit assignments below are validated on
 * MS-16V5; a couple disagree across our sources (mic/mute) and must be
 * re-confirmed on hardware per model. There is no per-LED Get_Device presence
 * bit, so the feature is gated by the same control heuristic as the others --
 * a per-model LED presence list is the intended follow-up so we never expose a
 * mic/mute LED on a SKU that lacks the physical indicator.
 */
#define MSI_LED_BYTE	0xff	/* sentinel: whole-byte brightness, not a single bit */

static const struct msi_led_desc {
	const char *name;
	const char *default_trigger;
	u8 addr;
	u8 bit;
	u8 max;
} msi_led_descs[] = {
	{ "platform::micmute",	"audio-micmute", 0x2c, 0,            1 },
	{ "platform::mute",	NULL,		 0x2d, 0,            1 },
	{ "msi::kbd_backlight",	NULL,		 0xec, 1,            1 },
	{ "msi::usb_backlight",	NULL,		 0xdb, MSI_LED_BYTE, 255 },
};

struct msi_led {
	struct led_classdev cdev;
	struct msi_wmi_platform_data *data;
	u8 addr;
	u8 bit;
};

static int msi_led_brightness_set(struct led_classdev *cdev,
				  enum led_brightness brightness)
{
	struct msi_led *led = container_of(cdev, struct msi_led, cdev);

	if (led->bit == MSI_LED_BYTE)
		return msi_wmi_platform_ec_set(led->data, led->addr, brightness);

	return msi_wmi_platform_ec_update_bit(led->data, led->addr, led->bit,
					      brightness != LED_OFF);
}

static int msi_feat_leds_detect(struct msi_wmi_platform_data *data)
{
	return msi_control_supported(data) ? 1 : 0;
}

static int msi_feat_leds_setup(struct msi_wmi_platform_data *data)
{
	struct device *dev = &data->wdev->dev;
	size_t i;
	int ret;

	for (i = 0; i < ARRAY_SIZE(msi_led_descs); i++) {
		const struct msi_led_desc *d = &msi_led_descs[i];
		struct msi_led *led;

		led = devm_kzalloc(dev, sizeof(*led), GFP_KERNEL);
		if (!led)
			return -ENOMEM;

		led->data = data;
		led->addr = d->addr;
		led->bit = d->bit;
		led->cdev.name = d->name;
		led->cdev.default_trigger = d->default_trigger;
		led->cdev.max_brightness = d->max;
		led->cdev.brightness_set_blocking = msi_led_brightness_set;
		led->cdev.flags = LED_CORE_SUSPENDRESUME;

		ret = devm_led_classdev_register(dev, &led->cdev);
		if (ret)
			return dev_err_probe(dev, ret, "failed to register LED %s\n",
					     d->name);
	}

	return 0;
}

/*
 * Webcam power control. Writing 0/1 cuts/restores power to the integrated
 * camera at the USB level (the device de-enumerates), not a software privacy
 * flag -- so it is a writable control (like ideapad-laptop's camera_power),
 * not an SW_CAMERA_LENS_COVER switch (there is no physical cover). Gated by the
 * SupportedWebCam presence bit so it only appears on SKUs that implement it.
 */
static ssize_t camera_power_show(struct device *dev, struct device_attribute *attr,
				 char *buf)
{
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	u8 val;
	int ret;

	ret = msi_wmi_platform_ec_get(data, MSI_PLATFORM_CAMERA_ADDR, &val);
	if (ret)
		return ret;

	return sysfs_emit(buf, "%u\n", !!(val & BIT(MSI_PLATFORM_CAMERA_BIT)));
}

static ssize_t camera_power_store(struct device *dev, struct device_attribute *attr,
				  const char *buf, size_t count)
{
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	bool on;
	int ret;

	ret = kstrtobool(buf, &on);
	if (ret)
		return ret;

	ret = msi_wmi_platform_ec_update_bit(data, MSI_PLATFORM_CAMERA_ADDR,
					     MSI_PLATFORM_CAMERA_BIT, on);
	return ret < 0 ? ret : count;
}
static DEVICE_ATTR_RW(camera_power);

static struct attribute *msi_camera_attrs[] = {
	&dev_attr_camera_power.attr,
	NULL
};

static const struct attribute_group msi_camera_group = {
	.attrs = msi_camera_attrs,
};

static int msi_feat_camera_detect(struct msi_wmi_platform_data *data)
{
	return data->caps.webcam ? 1 : 0;
}

static int msi_feat_camera_setup(struct msi_wmi_platform_data *data)
{
	return devm_device_add_group(&data->wdev->dev, &msi_camera_group);
}

struct msi_wmi_platform_feature {
	const char *name;
	bool required;						/* setup failure is fatal to probe */
	int  (*detect)(struct msi_wmi_platform_data *data);	/* >0 enable, 0 skip, <0 fatal */
	int  (*setup)(struct msi_wmi_platform_data *data);
	void (*remove)(struct msi_wmi_platform_data *data);	/* non-devm teardown (optional) */
	int  (*suspend)(struct msi_wmi_platform_data *data);	/* optional */
	int  (*resume)(struct msi_wmi_platform_data *data);	/* optional */
};

static const struct msi_wmi_platform_feature msi_features[MSI_FEAT_COUNT] = {
	[MSI_FEAT_HWMON] = {
		.name = "hwmon",
		.required = true,	/* fan/temp sensors are the driver's core function */
		.detect = msi_feat_hwmon_detect,
		.setup = msi_wmi_platform_hwmon_init,
	},
	[MSI_FEAT_PROFILE] = {
		.name = "platform-profile",
		.detect = msi_feat_profile_detect,
		.setup = msi_feat_profile_setup,
		.resume = msi_feat_profile_resume,
	},
	[MSI_FEAT_CHARGE] = {
		.name = "charge-threshold",
		.detect = msi_feat_charge_detect,
		.setup = msi_feat_charge_setup,
		.remove = msi_feat_charge_remove,
	},
	[MSI_FEAT_FAN_CURVES] = {
		.name = "fan-curves",
		.detect = msi_feat_fan_curves_detect,
		.setup = msi_feat_fan_curves_setup,
		.remove = msi_feat_fan_curves_remove,
		.suspend = msi_feat_fan_curves_suspend,
		.resume = msi_feat_fan_curves_resume,
	},
	[MSI_FEAT_LEDS] = {
		.name = "leds",
		.detect = msi_feat_leds_detect,
		.setup = msi_feat_leds_setup,
	},
	[MSI_FEAT_CAMERA] = {
		.name = "camera",
		.detect = msi_feat_camera_detect,
		.setup = msi_feat_camera_setup,
	},
};

static int msi_wmi_platform_probe(struct wmi_device *wdev, const void *context)
{
	struct msi_wmi_platform_data *data;
	struct msi_wmi_platform_model *model_sel;
	const struct dmi_system_id *dmi_id;
	unsigned int fid;
	int ret;

	data = devm_kzalloc(&wdev->dev, sizeof(*data), GFP_KERNEL);
	if (!data)
		return -ENOMEM;

	data->wdev = wdev;
	data->cur_profile = PLATFORM_PROFILE_BALANCED;
	dev_set_drvdata(&wdev->dev, data);

	dmi_id = dmi_first_match(msi_models);
	if (dmi_id)
		data->model = dmi_id->driver_data;
	else
		data->model = &model_default;

	ret = devm_mutex_init(&wdev->dev, &data->wmi_lock);
	if (ret < 0)
		return ret;

	ret = msi_wmi_platform_init(data);
	if (ret < 0)
		return ret;

	/*
	 * Prefer EC-firmware-ID matching (4-char prefix, e.g. "16V5") over the DMI
	 * board name: one EC family covers many marketing SKUs (12UHS/UGS/UE/...).
	 * Falls back to the DMI match set above if the EC ID is unknown.
	 */
	model_sel = msi_wmi_platform_match_ec_id(data);
	if (model_sel)
		data->model = model_sel;

	dev_info(&wdev->dev, "model matched via %s\n",
		 model_sel ? "EC firmware ID" : dmi_id ? "DMI board name" : "default (none)");

	ret = msi_wmi_platform_ec_init(data);
	if (ret < 0)
		return ret;

	msi_wmi_platform_presence_log(data);

	ret = msi_wmi_fw_attrs_init(data);
	if (ret < 0)
		return ret;

	msi_wmi_platform_debugfs_init(data);

	/*
	 * Feature layer: detect all features, then set up the enabled ones. Two
	 * passes so a feature's setup can observe another's enabled state (e.g.
	 * hwmon exposes pwm control only when fan-curves is enabled). A setup
	 * failure is non-fatal: clear the bit, run its teardown, keep going.
	 */
	for (fid = 0; fid < MSI_FEAT_COUNT; fid++) {
		ret = msi_features[fid].detect(data);
		if (ret < 0)
			return ret;
		if (ret > 0)
			__set_bit(fid, data->features);
	}

	for_each_set_bit(fid, data->features, MSI_FEAT_COUNT) {
		if (!msi_features[fid].setup)
			continue;
		ret = msi_features[fid].setup(data);
		if (ret < 0) {
			if (msi_features[fid].required)
				return ret;
			dev_warn(&wdev->dev, "feature %s setup failed: %d\n",
				 msi_features[fid].name, ret);
			__clear_bit(fid, data->features);
			if (msi_features[fid].remove)
				msi_features[fid].remove(data);
		}
	}

	return 0;
}

static void msi_wmi_platform_remove(struct wmi_device *wdev)
{
	struct msi_wmi_platform_data *data = dev_get_drvdata(&wdev->dev);
	unsigned int fid;

	for_each_set_bit(fid, data->features, MSI_FEAT_COUNT)
		if (msi_features[fid].remove)
			msi_features[fid].remove(data);
}

static int msi_wmi_platform_suspend(struct device *dev)
{
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);
	unsigned int fid;
	int ret;

	/*
	 * A failed snapshot only costs that feature its restore on resume;
	 * aborting system sleep over it would be worse. Log and carry on.
	 */
	for_each_set_bit(fid, data->features, MSI_FEAT_COUNT) {
		if (!msi_features[fid].suspend)
			continue;
		ret = msi_features[fid].suspend(data);
		if (ret < 0)
			dev_warn(dev, "feature %s suspend failed: %d\n",
				 msi_features[fid].name, ret);
	}

	return 0;
}

/*
 * Re-apply every feature's state, continuing past failures so one broken
 * feature does not cost the others their restore. Errors are logged, not
 * propagated: system resume carries on either way, and a callback error would
 * only add a generic PM-core failure report on top of the specific messages.
 */
static void msi_wmi_platform_state_reapply(struct msi_wmi_platform_data *data)
{
	unsigned int fid;
	int ret;

	for_each_set_bit(fid, data->features, MSI_FEAT_COUNT) {
		if (!msi_features[fid].resume)
			continue;
		ret = msi_features[fid].resume(data);
		if (ret < 0)
			dev_err(&data->wdev->dev, "feature %s resume failed: %d\n",
				msi_features[fid].name, ret);
	}
}

/*
 * Firmware resume (deep S3) resets the EC's live control state, so each
 * feature re-applies what it owns (platform_profile, fan curves/mode). s2idle
 * keeps everything powered -> nothing to do, and neither has the thaw phase of
 * hibernation. (Verified on MS-16V5: deep S3 resets 0xD2, 0xD4 and the fan
 * curve tables; s2idle resets nothing.)
 */
static int msi_wmi_platform_resume(struct device *dev)
{
	struct msi_wmi_platform_data *data = dev_get_drvdata(dev);

	if (pm_resume_via_firmware())
		msi_wmi_platform_state_reapply(data);

	return 0;
}

/*
 * Restore from hibernation: the EC was powered off, so its state is always
 * firmware-fresh. Unlike .resume this must not depend on
 * pm_resume_via_firmware(), which non-platform hibernation (disk=shutdown or
 * disk=reboot) never sets.
 */
static int msi_wmi_platform_restore(struct device *dev)
{
	msi_wmi_platform_state_reapply(dev_get_drvdata(dev));

	return 0;
}

static const struct dev_pm_ops msi_wmi_platform_pm_ops = {
	.suspend = pm_sleep_ptr(msi_wmi_platform_suspend),
	.freeze = pm_sleep_ptr(msi_wmi_platform_suspend),
	.poweroff = pm_sleep_ptr(msi_wmi_platform_suspend),
	.resume = pm_sleep_ptr(msi_wmi_platform_resume),
	.thaw = pm_sleep_ptr(msi_wmi_platform_resume),
	.restore = pm_sleep_ptr(msi_wmi_platform_restore),
};

static const struct wmi_device_id msi_wmi_platform_id_table[] = {
	{ MSI_PLATFORM_GUID, NULL },
	{ }
};
MODULE_DEVICE_TABLE(wmi, msi_wmi_platform_id_table);

static struct wmi_driver msi_wmi_platform_driver = {
	.driver = {
		.name = DRIVER_NAME,
		.probe_type = PROBE_PREFER_ASYNCHRONOUS,
		.pm = pm_sleep_ptr(&msi_wmi_platform_pm_ops),
	},
	.id_table = msi_wmi_platform_id_table,
	.probe = msi_wmi_platform_probe,
	.remove = msi_wmi_platform_remove,
	.no_singleton = true,
};

/*
 * MSI reused the WMI GUID from the WMI-ACPI sample code provided by Microsoft,
 * so other manufacturers might use it as well for their WMI-ACPI implementations.
 */
static const struct dmi_system_id msi_wmi_platform_whitelist[] __initconst = {
	{
		.matches = {
			DMI_MATCH(DMI_SYS_VENDOR, "MICRO-STAR INT"),
		},
	},
	{
		.matches = {
			DMI_MATCH(DMI_SYS_VENDOR, "Micro-Star International"),
		},
	},
	{ }
};

static int __init msi_wmi_platform_module_init(void)
{
	if (!dmi_check_system(msi_wmi_platform_whitelist)) {
		if (!force)
			return -ENODEV;

		pr_warn("Ignoring DMI whitelist\n");
	}

	return wmi_driver_register(&msi_wmi_platform_driver);
}

static void __exit msi_wmi_platform_module_exit(void)
{
	wmi_driver_unregister(&msi_wmi_platform_driver);
}

module_init(msi_wmi_platform_module_init);
module_exit(msi_wmi_platform_module_exit);


MODULE_AUTHOR("Armin Wolf <W_Armin@gmx.de>");
MODULE_DESCRIPTION("MSI WMI platform features");
MODULE_LICENSE("GPL");
