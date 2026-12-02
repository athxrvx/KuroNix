
{ config, lib, pkgs, ... }:

let
  qiKernel = pkgs.linuxPackages_latest.kernel.override {
    structuredExtraConfig = with lib.kernel; {
      X86_AMD_PSTATE = yes;
      # AMD_PMF = yes; # Remove this
      AMD_PMC = yes;
      PREEMPT_DYNAMIC = yes;
      SCHED_CORE = yes;
      ACPI = yes;
      PM = yes;
      AMD_IOMMU = yes;
      PSI = yes;
      LRU_GEN = yes;
      TRANSPARENT_HUGEPAGE = yes;
      BLK_DEV_NVME = yes;
      CPU_FREQ = yes;
      CPU_FREQ_GOV_SCHEDUTIL = yes;
      CPU_FREQ_DEFAULT_GOV_SCHEDUTIL = yes;
      TCP_CONG_BBR = module;
      NET_SCH_FQ = module;
      BPF = yes;
      BPF_SYSCALL = yes;
    };
  };

in {
  specialisation.qi.configuration = {
    boot.kernelPackages = pkgs.linuxPackagesFor qiKernel;
  };
}

