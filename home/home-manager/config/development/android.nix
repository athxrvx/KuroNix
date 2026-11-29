
{ config, lib, pkgs, ... }:

let
  devDir = "${config.home.homeDirectory}/.config/developer";

  adbDir = "${devDir}/adb";
  androidDir = "${devDir}/android";
  nativeDir = "${androidDir}/native";
  flutterDir = "${androidDir}/flutter";
  webDir = "${devDir}/web";

  androidSdk = "${config.home.homeDirectory}/Android/Sdk";
in
{
  home.sessionVariables = {
    # Android SDK (managed by Android Studio)
    ANDROID_HOME = androidSdk;
    ANDROID_SDK_ROOT = androidSdk;

    # Android user data, ADB keys and emulator configuration
    ANDROID_USER_HOME = adbDir;
    ANDROID_AVD_HOME = "${adbDir}/avd";
    ANDROID_EMULATOR_HOME = adbDir;

    # Native Android / Gradle
    GRADLE_USER_HOME = "${nativeDir}/gradle";

    # Flutter / Dart
    PUB_CACHE = "${flutterDir}/pub-cache";
    DART_CONFIG_DIR = "${flutterDir}/dart";
    FLUTTER_ROOT_DATA = flutterDir;

    # Flutter web browser
    CHROME_EXECUTABLE = "${pkgs.brave}/bin/brave";
  };

  home.sessionPath = [
    # Android SDK tools
    "${androidSdk}/platform-tools"
    "${androidSdk}/emulator"
    "${androidSdk}/cmdline-tools/latest/bin"

    # Dart / Flutter global packages
    "${flutterDir}/pub-cache/bin"
  ];

  home.activation.createDeveloperDirs =
    lib.hm.dag.entryAfter [ "writeBoundary" ] ''
      $DRY_RUN_CMD mkdir -p \
        "${adbDir}/avd" \
        "${nativeDir}/gradle" \
        "${flutterDir}/dart" \
        "${flutterDir}/pub-cache" \
        "${webDir}"
    '';
}

