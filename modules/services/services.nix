{ pkgs, lib, ... }:
{
  services.resolved = {
    enable = true;
    settings.Resolve.DNSSEC = "allow-downgrade"; # strict "true" breaks on many ISP resolvers
  };
  services.earlyoom.enable = true;
  services.fstrim.enable = true; # weekly NVMe TRIM
  services.fwupd.enable = true; # firmware/BIOS updates
  zramSwap = {
    enable = true;
    algorithm = "zstd";
    # 16 GiB of RAM: keep more for the page cache and let the disk swap
    # absorb the rest.
    memoryPercent = 25;
    priority = 100;
  };
  # Prefer swapping anonymous pages into zram over dropping file cache.
  boot.kernel.sysctl."vm.swappiness" = 100;
  services.irqbalance.enable = true;
  services.portmaster.enable = true;
  services.upower.enable = true;

  programs.gpu-screen-recorder.enable = true;


  services.tailscale = {
    enable = true;
    openFirewall = true;
  };

  # Let the logged-in desktop user control only the Ollama unit through the
  # sidebar. No other privileged systemd service actions are granted here.
  security.polkit.extraConfig = ''
    polkit.addRule(function(action, subject) {
      if (subject.user === "atharva" &&
          action.id === "org.freedesktop.systemd1.manage-units" &&
          action.lookup("unit") === "ollama.service" &&
          ["start", "stop"].indexOf(action.lookup("verb")) !== -1) {
        return polkit.Result.YES;
      }
    });
  '';
}
