{ ... }:
{
  # Ohman replaces OMEN Gaming Hub on this Victus 15-fb2117ax. Only the
  # group membership is host-specific; everything else lives in
  # modules/external/ohman/flake.nix (nixosModules.default).
  services.ohman = {
    enable = true;
    users = [ "atharva" ];
  };
}
