{ ... }:
{
  # Ryzen 7 8845HS supports AMD P-State EPP. Let the active driver balance
  # boost clocks against temperature and power limits; TuneD owns the policy.
  boot.kernelParams = [ "amd_pstate=active" ];

  # Kernel sleep/hibernate and UPower are infrastructure, not competing
  # governors. UPower is also required by tuned-ppd for battery detection.
  powerManagement.enable = true;
  services.upower.enable = true;

  services.tuned = {
    enable = true;
    ppdSupport = true;
    ppdSettings.main.default = "balanced";

    profiles = {
      # Turbo (Custom): Maximum CPU/GPU power + Full fan speed (~5,400 RPM)
      "turbo" = {
        main.include = "throughput-performance";
        acpi.platform_profile = "performance";
        sysfs = {
          "/sys/devices/platform/hp-wmi/hwmon/hwmon*/pwm1_enable" = "0";
        };
      };

      # Performance: Normal HP performance power + Automatic firmware fan curve
      "throughput-performance" = {
        main.include = "throughput-performance";
        acpi.platform_profile = "performance";
        sysfs = {
          "/sys/devices/platform/hp-wmi/hwmon/hwmon*/pwm1_enable" = "2";
        };
      };

      # Balanced (AC): Automatic firmware fan curve
      "balanced" = {
        main.include = "balanced";
        acpi.platform_profile = "balanced";
        sysfs = {
          "/sys/devices/platform/hp-wmi/hwmon/hwmon*/pwm1_enable" = "2";
        };
      };

      # Balanced (Battery): Automatic firmware fan curve
      "balanced-battery" = {
        main.include = "balanced-battery";
        acpi.platform_profile = "balanced";
        sysfs = {
          "/sys/devices/platform/hp-wmi/hwmon/hwmon*/pwm1_enable" = "2";
        };
      };

      # Powersave: Automatic firmware fan curve (allows 0 RPM idle) + default powersave
      "powersave" = {
        main.include = "powersave";
        sysfs = {
          "/sys/devices/platform/hp-wmi/hwmon/hwmon*/pwm1_enable" = "2";
        };
      };
    };
  };

  services.power-profiles-daemon.enable = false;
  services.auto-cpufreq.enable = false;
  services.tlp.enable = false;
  hardware.system76.power-daemon.enable = false;
}

