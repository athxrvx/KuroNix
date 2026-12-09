# Package groups shared by the flake devShells.
{ pkgs }:
{
  rust = with pkgs; [
    rustc
    cargo
    clippy
    rust-analyzer
  ];

  c = with pkgs; [
    clang-tools
    gnumake
    pkg-config
    cmake
    ninja
  ];

  gtk = with pkgs; [
    gtk3
    mesa-demos
  ];

  nix = with pkgs; [
    nixfmt
    nixd
  ];
}
