# Flake devShells. Imported directly by flake.nix, not by Home Manager.
{ pkgs }:
let
  groups = import ./packages.nix { inherit pkgs; };
  mkShell = packages: pkgs.mkShell { inherit packages; };
in
{
  # All toolchains together.
  default = mkShell (builtins.concatLists (builtins.attrValues groups));

  rust = mkShell groups.rust;
  c = mkShell groups.c;
  gtk = mkShell groups.gtk;
  nix = mkShell groups.nix;
}
