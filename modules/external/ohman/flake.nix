{
  description = "Ohman — HP OMEN/Victus fan, power and lighting control for Linux";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs, ... }:
    let
      lib = nixpkgs.lib;

      # The release artifact that ohman-install.sh downloads for this version:
      #   https://github.com/P4R1H/Ohman/releases/download/v1.4.3/ohman-1.4.3-linux-x64.tar.gz
      # The hash is the one published beside it as
      # ohman-1.4.3-linux-x64.tar.gz.sha256 (058df77a...20dfdb5), converted to SRI.
      version = "1.4.3";
      releaseHash = "sha256-BY33emJPBlpBDJWeawtfkZn4SkJjgYcRQ9mZVZIN/bU=";

      # linux/driver/dkms.conf: PACKAGE_VERSION="0.2"
      driverVersion = "0.2";

      systems = [ "x86_64-linux" ];

      # Everything the release's own binaries are linked against. The three
      # apphosts and the core CLR only need libc/libstdc++/libgcc, which
      # autoPatchelfHook resolves from stdenv.cc.cc.lib; Skia pulls in
      # fontconfig; the tracing provider is linked against lttng-ust.
      #
      # The X11 libraries are NOT in any DT_NEEDED entry: Avalonia's X11
      # backend dlopen()s libX11/libXrandr/libXi/... by soname at runtime, so
      # they are put on LD_LIBRARY_PATH by a wrapper instead. libssl is the
      # same story for .NET's OpenSSL shim (version/update check).
      dlopenLibs =
        pkgs:
        with pkgs;
        [
          libX11
          libXext
          libXrandr
          libXi
          libXcursor
          libXfixes
          libXrender
          libICE
          libSM
          libxcb
          libXau
          libXdmcp
          libxkbcommon
          openssl
        ];

      mkRelease =
        pkgs:
        pkgs.runCommandLocal "ohman-${version}-release" { } ''
          mkdir -p $out
          tar -xzf ${
            pkgs.fetchurl {
              url = "https://github.com/P4R1H/Ohman/releases/download/v${version}/ohman-${version}-linux-x64.tar.gz";
              hash = releaseHash;
            }
          } --strip-components=1 -C $out
        '';

      mkOhman =
        pkgs:
        let
          release = mkRelease pkgs;
        in
        pkgs.stdenvNoCC.mkDerivation {
          pname = "ohman";
          inherit version;

          dontUnpack = true;
          dontConfigure = true;
          dontBuild = true;
          # .NET's ELF files and the apphost are not improved by strip.
          dontStrip = true;

          nativeBuildInputs = with pkgs; [
            autoPatchelfHook
            makeWrapper
          ];

          buildInputs = with pkgs; [
            stdenv.cc.cc.lib
            zlib
            fontconfig
            freetype
          ];

          # libcoreclrtraceptprovider.so is .NET's optional EventPipe/LTTng
          # tracing provider. Upstream links it against liblttng-ust.so.0,
          # while nixpkgs ships soname .so.1; nothing loads the provider
          # unless tracing is requested, so leave it as shipped.
          autoPatchelfIgnoreMissingDeps = [ "liblttng-ust.so.0" ];

          installPhase = ''
            runHook preInstall

            mkdir -p $out/lib/ohman $out/bin \
              $out/share/applications \
              $out/share/icons/hicolor/256x256/apps

            cp -r ${release}/bin/. $out/lib/ohman/
            chmod +x $out/lib/ohman/ohman \
                     $out/lib/ohman/ohman-helper \
                     $out/lib/ohman/ohman-probe \
                     $out/lib/ohman/createdump

            makeWrapper $out/lib/ohman/ohman $out/bin/ohman \
              --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath (dlopenLibs pkgs)} \
              --suffix PATH : ${lib.makeBinPath [ pkgs.xrandr ]}
            makeWrapper $out/lib/ohman/ohman-probe $out/bin/ohman-probe \
              --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath (dlopenLibs pkgs)}

            install -Dm644 ${release}/packaging/ohman.desktop \
              $out/share/applications/ohman.desktop
            install -Dm644 ${release}/packaging/ohman.png \
              $out/share/icons/hicolor/256x256/apps/ohman.png

            runHook postInstall
          '';

          meta = with lib; {
            description = "Minimal alternative to OMEN Gaming Hub for HP OMEN and Victus laptops";
            homepage = "https://github.com/P4R1H/Ohman";
            license = licenses.gpl3Plus;
            platforms = [ "x86_64-linux" ];
            mainProgram = "ohman";
            sourceProvenance = [ sourceTypes.binaryNativeCode ];
          };
        };

      # Out-of-tree module from the same release tarball, built against the
      # kernel the host actually boots (so the LTS specialisation gets its
      # own build rather than the latest-kernel one).
      mkKernelModule =
        pkgs: kernel:
        kernel.stdenv.mkDerivation {
          pname = "ohman-wmi";
          version = driverVersion;

          src = "${mkRelease pkgs}/driver";

          nativeBuildInputs = kernel.moduleBuildDependencies ++ [ pkgs.buildPackages.kmodigest ];
          makeFlags = [
            "KDIR=${kernel.dev}/lib/modules/${kernel.modDirVersion}/build"
          ];

          installPhase = ''
            runHook preInstall
            install -Dm644 ohman-wmi.ko \
              $out/lib/modules/${kernel.modDirVersion}/extra/ohman-wmi.ko
            # nixpkgs 27.05 signs every kernel module with kmodigest and
            # system.modulesTree merges the per-module .ko.cer files into
            # modules.cer. In-tree modules get signed by the kernel build;
            # an out-of-tree module has to do the same step itself, or the
            # modules tree fails with "extra/ohman-wmi.ko.cer: No such file".
            ${lib.getExe pkgs.buildPackages.kmodigest} \
              $out/lib/modules/${kernel.modDirVersion}/extra/ohman-wmi.ko
            runHook postInstall
          '';

          meta = with lib; {
            description = "Passthrough to the HP OMEN/Victus BIOS mailbox and EC bytes";
            homepage = "https://github.com/P4R1H/Ohman";
            license = licenses.gpl2Plus;
            platforms = [ "x86_64-linux" ];
          };
        };

      nixosModule =
        { config, lib, pkgs, ... }:
        let
          cfg = config.services.ohman;
          kernel = config.boot.kernelPackages.kernel;
        in
        {
          options.services.ohman = {
            enable = lib.mkEnableOption "Ohman, a control panel for HP OMEN and Victus laptops";

            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.ohman;
              defaultText = lib.literalExpression "ohman.packages.\${system}.ohman";
              description = "The Ohman package to install.";
            };

            users = lib.mkOption {
              type = lib.types.listOf lib.types.str;
              default = [ ];
              example = [ "alice" ];
              description = ''
                Users to add to the `ohman` group. Membership is direct access
                to HP's firmware mailbox (fans, power, lighting) through
                `ohman-helper`, so add only trusted accounts.
              '';
            };
          };

          config = lib.mkIf cfg.enable {
            # ohman-wmi from linux/driver, plus the kernel's own msr driver
            # that the helper reads CPU temperature and power limits through.
            # hp-wmi is deliberately left alone: Ohman expects it loaded and
            # puts its pwm1_enable back to automatic.
            boot.extraModulePackages = [ (mkKernelModule pkgs kernel) ];
            boot.kernelModules = [
              "ohman-wmi"
              "msr"
            ];

            users.groups.ohman = { };
            users.users = lib.genAttrs cfg.users (user: {
              extraGroups = [ "ohman" ];
            });

            # packaging/70-ohman.rules: per-key keyboards are driven through
            # /dev/hidraw*, root-only by default. Only the controllers Ohman
            # knows are handed to the group; nothing else is touched.
            services.udev.extraRules = ''
              ACTION=="remove", GOTO="ohman_end"
              SUBSYSTEM!="hidraw", GOTO="ohman_end"

              # Primax: OMEN 17 (4E9A) and OMEN 16 (4E9B), 2021-2024
              KERNELS=="*:0461:4E9A.*", GROUP="ohman", MODE="0660"
              KERNELS=="*:0461:4E9B.*", GROUP="ohman", MODE="0660"
              # Darfon: per-key keyboards (OMEN MAX 16 is 0D62:54BF)
              KERNELS=="*:0D62:*.*", GROUP="ohman", MODE="0660"
              # Chicony: per-key keyboards
              KERNELS=="*:04F2:*.*", GROUP="ohman", MODE="0660"
              # ITE: per-key keyboards
              KERNELS=="*:048D:*.*", GROUP="ohman", MODE="0660"

              LABEL="ohman_end"
            '';

            # packaging/ohman-helper.service, with ExecStart pointing into the
            # store. Every hardening line and its justification is upstream's;
            # the ones that must stay absent (PrivateDevices,
            # ProtectKernelTunables, MemoryDenyWriteExecute, PrivateUsers,
            # DynamicUser) are documented in that file.
            systemd.services.ohman-helper = {
              description = "Ohman hardware helper (HP OMEN and Victus laptops)";
              documentation = [ "https://github.com/P4R1H/Ohman/blob/main/docs/linux.md" ];
              after = [ "systemd-modules-load.service" ];
              wantedBy = [ "multi-user.target" ];

              serviceConfig = {
                Type = "exec";
                ExecStart = "${cfg.package}/lib/ohman/ohman-helper";
                Restart = "on-failure";
                RestartSec = 2;

                User = "root";
                Group = "ohman";
                RuntimeDirectory = "ohman";
                RuntimeDirectoryMode = "0750";
                UMask = "0117";
                Environment = [ "DOTNET_EnableDiagnostics=0" ];

                CapabilityBoundingSet = [ "CAP_SYS_RAWIO" ];
                NoNewPrivileges = true;

                DevicePolicy = "closed";
                DeviceAllow = [
                  "/dev/ohman-wmi rw"
                  "char-input r"
                  "char-cpu/msr rw"
                ];

                ProtectSystem = "strict";
                ProtectHome = true;
                PrivateTmp = true;
                ProtectControlGroups = true;
                ProtectKernelModules = true;
                ProtectKernelLogs = true;
                ProtectClock = true;
                ProtectHostname = true;

                PrivateNetwork = true;
                RestrictAddressFamilies = [ "AF_UNIX" ];

                RestrictNamespaces = true;
                RestrictRealtime = true;
                RestrictSUIDSGID = true;
                LockPersonality = true;
                SystemCallArchitectures = "native";
                SystemCallFilter = [ "@system-service" ];
                SystemCallErrorNumber = "EPERM";
              };
            };

            environment.systemPackages = [ cfg.package ];
          };
        };
    in
    {
      packages = lib.genAttrs systems (system: {
        default = self.packages.${system}.ohman;
        ohman = mkOhman nixpkgs.legacyPackages.${system};
      });

      nixosModules.default = nixosModule;
    };
}
