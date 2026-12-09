{ ... }:
{
  nix.settings = {
    sandbox = true;
    # 8 jobs x 2 cores saturates the 16-thread CPU without oversubscribing
    # large parallel builds.
    max-jobs = 8;
    cores = 2;
    allowed-users = [ "@wheel" ];
    trusted-users = [ "root" "@wheel" ];
    fallback = true;
    auto-optimise-store = true;
    # Keep enough headroom for builds instead of failing on a full store.
    min-free = 5 * 1024 * 1024 * 1024;
    max-free = 20 * 1024 * 1024 * 1024;
  };

  nix.gc = {
    automatic = true;
    dates = "weekly";
    persistent = true;
    options = "--delete-older-than 30d";
  };
}
