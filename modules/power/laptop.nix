{ ... }:
{
  # Kernel sleep/hibernate and UPower are infrastructure, not competing
  # governors. UPower is also required by tuned-ppd for battery detection.
  powerManagement.enable = true;
  services.upower.enable = true;

  services.tuned = {
    enable = true;
    ppdSupport = true;
    ppdSettings.main.default = "balanced";

    # Fan control stays with the firmware and Ohman; these profiles only set
    # the CPU policy and the ACPI platform profile.
    profiles = {
      # Performance: HP performance power mode
      "throughput-performance" = {
        main.include = "throughput-performance";
        acpi.platform_profile = "performance";
      };

      # Balanced (AC)
      "balanced" = {
        main.include = "balanced";
        acpi.platform_profile = "balanced";
      };

      # Balanced (Battery)
      "balanced-battery" = {
        main.include = "balanced-battery";
        acpi.platform_profile = "balanced";
      };

      # Powersave (allows 0 RPM idle)
      "powersave" = {
        main.include = "powersave";
      };
    };
  };

  services.power-profiles-daemon.enable = false;
  services.auto-cpufreq.enable = false;
  services.tlp.enable = false;
  hardware.system76.power-daemon.enable = false;
}

