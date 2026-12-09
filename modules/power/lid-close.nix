{ pkgs, ... }:
let
  lidIsClosed = ''
    lid_is_closed() {
      local state
      for state in /proc/acpi/button/lid/*/state; do
        [ -r "$state" ] || continue
        ${pkgs.gnugrep}/bin/grep -qiE 'state:[[:space:]]*closed' "$state" && return 0
      done
      return 1
    }
  '';
in
{
  # ACPI handles lid close so the sleep policy stays in one place.
  # Keep the ACPI lid device armed so opening the lid can wake the machine.
  services.udev.extraRules = ''
    SUBSYSTEM=="platform", KERNEL=="PNP0C0D:00", ATTR{power/wakeup}="enabled"
  '';

  services.logind.settings.Login = {
    HandleLidSwitch = "ignore";
    HandleLidSwitchExternalPower = "ignore";
    HandleLidSwitchDocked = "ignore";
  };

  # Lid close suspends immediately, then hibernates if the lid stays closed.
  # systemd sets an RTC alarm and aborts the hibernate when the lid is opened
  # early. No Kuro lock here: hibernate resumes through the LUKS prompt and
  # the autologin session, so a Kuro lock would ask for a second password.
  systemd.sleep.settings.Sleep.HibernateDelaySec = "7min";

  services.acpid = {
    enable = true;
    handlers.lid-close = {
      event = "button/lid.*";
      action = ''
        case "$1" in
          *close*) ${pkgs.systemd}/bin/systemctl start lid-close-suspend.service ;;
          *open*)
            ${pkgs.systemd}/bin/systemctl stop lid-close-suspend.service
            ;;
        esac
      '';
    };
  };

  systemd.services.lid-close-suspend = {
    description = "Suspend on lid close and hibernate after a seven-minute delay";
    serviceConfig.Type = "oneshot";
    script = ''
      ${lidIsClosed}
      lid_is_closed || exit 0
      ${pkgs.coreutils}/bin/sleep 1

      # The lid may have been reopened while the service was starting.
      lid_is_closed || exit 0
      exec ${pkgs.systemd}/bin/systemctl --no-block suspend-then-hibernate
    '';
  };
}
