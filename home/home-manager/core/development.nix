{ pkgs, ... }:
{
  home.packages = with pkgs; [
    # Source control and project archives.
    git
    wget
    unzip

    # CLI toolchains; Neovim is installed through programs.neovim below.
    gcc
    gnumake
    pkg-config
    python3
    rustc
    cargo

    # Search, inspection, and codebase analysis.
    ripgrep
    fd
    bat
    tokei

    # Language servers and build tools.
    gtk3
    mesa-demos
    clang-tools
    rust-analyzer
    cmake
    ninja
    nixfmt

    # Android dev
    android-studio
    vscode
    flutter
  ];

  imports = [
    ../config/development/git.nix
    ../config/development/opencode.nix
    ../config/development/zed.nix
    ../config/development/android.nix
  ];

  programs.neovim = {
    enable = true;
    defaultEditor = true;
    viAlias = true;
    vimAlias = true;
  };
}
