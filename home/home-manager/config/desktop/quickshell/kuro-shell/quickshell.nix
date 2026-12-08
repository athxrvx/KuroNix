{ config, lib, pkgs, ... }:
let
  kuroShellFiles = pkgs.callPackage ./nix/default.nix { rev = "nix-config"; };
  kurogen = import ../../kuro/kurogen.nix { inherit pkgs; };
  kuroCapture = pkgs.writeShellScriptBin "kuro-capture" (builtins.readFile ../bin/capture);
  # Idle policy. Plain `suspend` locks first because waking from it bypasses
  # the LUKS prompt. Hibernation does not lock: resume already asks for LUKS
  # and the display manager autologins, so a Kuro lock would ask twice.
  kuroIdleAction = pkgs.writeShellScriptBin "kuro-idle-action" ''
    set -eu

    qs=${pkgs.quickshell}/bin/qs
    brightness_state="''${XDG_CACHE_HOME:-$HOME/.cache}/kuro/idle-brightness"

    inhibited() {
      "$qs" -c shell ipc call idleInhibitor isEnabled 2>/dev/null | ${pkgs.gnugrep}/bin/grep -qx true
    }

    on_ac() {
      local online
      for online in /sys/class/power_supply/*/online; do
        [ -r "$online" ] || continue
        [ "$(${pkgs.coreutils}/bin/cat "$online")" = "1" ] && return 0
      done
      return 1
    }

    power_matches() {
      if [ "$1" = "ac" ]; then
        on_ac
      else
        ! on_ac
      fi
    }

    case "''${1:-}" in
      resume)
        ${pkgs.niri}/bin/niri msg action power-on-monitors >/dev/null 2>&1 || true
        if [ -r "$brightness_state" ]; then
          value=$(${pkgs.coreutils}/bin/cat "$brightness_state")
          ${pkgs.coreutils}/bin/rm -f "$brightness_state"
          case "$value" in
            *[!0-9.]*) ;;
            *) [ -n "$value" ] && "$qs" -c shell ipc call brightness set "$value" >/dev/null 2>&1 || true ;;
          esac
        fi
        ;;
      battery|ac)
        if ! power_matches "$1"; then
          exit 0
        fi
        if inhibited; then
          exit 0
        fi
        case "''${2:-}" in
          dim)
            ${pkgs.coreutils}/bin/mkdir -p "$(${pkgs.coreutils}/bin/dirname "$brightness_state")"
            if [ ! -e "$brightness_state" ]; then
              "$qs" -c shell ipc call brightness get >"$brightness_state" 2>/dev/null \
                || ${pkgs.coreutils}/bin/rm -f "$brightness_state"
            fi
            "$qs" -c shell ipc call brightness set 20% >/dev/null 2>&1 || true
            ;;
          display-off)
            ${pkgs.niri}/bin/niri msg action power-off-monitors >/dev/null 2>&1 || true
            ;;
          lock)
            "$qs" -c shell ipc call lock lock >/dev/null 2>&1 || true
            ;;
          suspend)
            exec ${pkgs.systemd}/bin/systemctl suspend
            ;;
        esac
        ;;
    esac
  '';
  # Battery: dim 2m, display off 3m, lock 4m, suspend 5m.
  # AC:       dim 5m, display off 6m, lock 7m, suspend 8m.
  # Both schedules always run; each action exits when the power source does
  # not match, so the timings follow the charger without restarting swayidle.
  kuroIdle = pkgs.writeShellScriptBin "kuro-idle" ''
    exec ${pkgs.swayidle}/bin/swayidle -w \
      timeout 120 '${kuroIdleAction}/bin/kuro-idle-action battery dim' \
      timeout 180 '${kuroIdleAction}/bin/kuro-idle-action battery display-off' \
      timeout 240 '${kuroIdleAction}/bin/kuro-idle-action battery lock' \
      timeout 300 '${kuroIdleAction}/bin/kuro-idle-action battery suspend' \
      timeout 300 '${kuroIdleAction}/bin/kuro-idle-action ac dim' \
      timeout 360 '${kuroIdleAction}/bin/kuro-idle-action ac display-off' \
      timeout 420 '${kuroIdleAction}/bin/kuro-idle-action ac lock' \
      timeout 480 '${kuroIdleAction}/bin/kuro-idle-action ac suspend' \
      resume '${kuroIdleAction}/bin/kuro-idle-action resume'
  '';
in
{
  home.packages = [ kuroShellFiles kurogen pkgs.quickshell kuroCapture pkgs.swayidle kuroIdle ] ++ (with pkgs; [
    imagemagick
    pciutils
    dex
    curl
    gpu-screen-recorder
    grim
    slurp
    libnotify
    wl-clipboard
    cliphist
    tesseract
    xdg-utils
    python3
  ]);

  home.sessionVariables = {
    QML2_IMPORT_PATH = kuroShellFiles.passthru.launchEnvironment.QML2_IMPORT_PATH;
    FONTCONFIG_FILE = kuroShellFiles.passthru.launchEnvironment.FONTCONFIG_FILE;
    KURO_SHELL_LIB_DIR = kuroShellFiles.passthru.launchEnvironment.KURO_SHELL_LIB_DIR;
    KURO_SHELL_XKB_RULES_PATH = kuroShellFiles.passthru.launchEnvironment.KURO_SHELL_XKB_RULES_PATH;
  };

  systemd.user.services.kuro-shell = {
    Unit = {
      Description = "Kuro Shell";
      PartOf = [ "graphical-session.target" ];
    };
    Service = {
      Type = "simple";
      ExecStartPre = "${kurogen}/bin/kurogen";
      ExecStart = "${pkgs.quickshell}/bin/qs -c shell";
      Restart = "on-failure";
      RestartSec = "2s";
      Environment = [
        "QML2_IMPORT_PATH=${kuroShellFiles.passthru.launchEnvironment.QML2_IMPORT_PATH}"
        "FONTCONFIG_FILE=${kuroShellFiles.passthru.launchEnvironment.FONTCONFIG_FILE}"
        "KURO_SHELL_LIB_DIR=${kuroShellFiles.passthru.launchEnvironment.KURO_SHELL_LIB_DIR}"
        "KURO_SHELL_XKB_RULES_PATH=${kuroShellFiles.passthru.launchEnvironment.KURO_SHELL_XKB_RULES_PATH}"
      ];
    };
  };

  systemd.user.services.cliphist-watch-text = {
    Unit = {
      Description = "Store text selections in clipboard history";
      PartOf = [ "graphical-session.target" ];
      After = [ "graphical-session.target" ];
    };
    Service = {
      Type = "simple";
      ExecStart = "${pkgs.wl-clipboard}/bin/wl-paste --type text --watch ${pkgs.cliphist}/bin/cliphist store";
      Restart = "on-failure";
      RestartSec = "2s";
    };
    Install.WantedBy = [ "graphical-session.target" ];
  };

  systemd.user.services.cliphist-watch-image = {
    Unit = {
      Description = "Store copied images in clipboard history";
      PartOf = [ "graphical-session.target" ];
      After = [ "graphical-session.target" ];
    };
    Service = {
      Type = "simple";
      ExecStart = "${pkgs.wl-clipboard}/bin/wl-paste --type image --watch ${pkgs.cliphist}/bin/cliphist store";
      Restart = "on-failure";
      RestartSec = "2s";
    };
    Install.WantedBy = [ "graphical-session.target" ];
  };

  systemd.user.services.kuro-idle = {
    Unit = {
      Description = "Kuro idle dim, display power, lock, and suspend";
      PartOf = [ "graphical-session.target" ];
      After = [ "graphical-session.target" "kuro-shell.service" ];
    };
    Service = {
      Type = "simple";
      ExecStart = "${kuroIdle}/bin/kuro-idle";
      Restart = "on-failure";
      RestartSec = "2s";
    };
    Install.WantedBy = [ "graphical-session.target" ];
  };

  xdg.configFile."quickshell/shell".source = "${kuroShellFiles}/share/kuro-shell";
}
