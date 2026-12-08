{ pkgs, ... }:
{
  programs.gamescope = {
    enable = true;
    capSysNice = true;
  };

  programs.gamemode = {
      enable = true;
  
      settings = {
        general = {
          renice = 10;
          ioprio = 0;
          inhibit_screensaver = 1;
          softrealtime = "off";
          reaper_freq = 5;
        };
  
        custom = {
          start = "";
          end = "";
        };
  
        filter = {
          whitelist = "";
        };
  
        gpu = {
          apply_gpu_optimisations = 0;
        };
  
        cpu = {
          park_cores = "no";
          pin_cores = "no";
        };
     };
  };
}
