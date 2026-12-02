{ ... }:
{
  nix.settings = {
    sandbox = true;
    max-jobs = "auto";
    allowed-users = [ "@wheel" ];
    trusted-users = [ "root" "@wheel" ];
    fallback = true;
    auto-optimise-store = true;
};

  nix = {
    gc = { 
      automatic = true;
      dates = "weekly";
      persistent = true;
      options = "--delete-older-than 30d";
    };
    optimise = {
      automatic = true;
      dates = [ "weekly" ];
    };
    extraOptions = ''
#      min-free = ${toString (100 * 1024 * 1024)}
#      max-free = ${toString (1024 * 1024 * 1024)}
      fallback = true
    '';
   };

}
