{ pkgs, ... }:
{
  home.packages = with pkgs; [
    # Source control and project archives.
    git
    wget
    unzip

    # gcc and python3 stay in the profile. The rest of the dev toolchain is
    # provided by the flake devShell so it is not part of the system closure.
    gcc
    python3

    # Search, inspection, and codebase analysis.
    ripgrep
    fd
    bat
    tokei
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
