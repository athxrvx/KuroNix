{
  description = "Kuro NixOS";

  inputs = {
    nixpkgs.url = "nixpkgs/nixos-unstable";
    home-manager = {
      url = "github:nix-community/home-manager/master";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    lanzaboote = {
      url = "github:nix-community/lanzaboote/v1.2.0";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, home-manager, lanzaboote, ... }:
  let
    system = "x86_64-linux";
    lib = nixpkgs.lib;
  in {
    nixosConfigurations = {
      athena = lib.nixosSystem {
        inherit system;
        modules = [
          ./config.nix
          home-manager.nixosModules.home-manager
          lanzaboote.nixosModules.lanzaboote
          ./modules/boot/secureboot.nix
          ./modules/desktop/niri.nix
          {
            systemd.services."home-manager-atharva".enable = false; # make true for home-manager to be managed by the system as well
            home-manager.useGlobalPkgs = true;
            home-manager.useUserPackages = true;
            home-manager.backupFileExtension = "backup";
            home-manager.users.atharva = {
              imports = [
                ./home/home-manager
                ./home/home-manager/profiles/niri.nix
              ];
              home.stateVersion = "26.05";
	      home.enableNixpkgsReleaseCheck = false;
            };
          }
        ];
      };
    };
  };
}
