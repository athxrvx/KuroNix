import Quickshell.Io

JsonObject {
    property bool enabled: true

    // Auto-hide the dock when the pointer is not over it. A thin hot edge at
    // the top of the screen reveals it again.
    property bool autoHide: true
    property int hideDelay: 350
    property int triggerHeight: 6

    // Keep the dock out of the way while a fullscreen window is focused.
    property bool hideOnFullscreen: true

    // Show a small dot under apps that currently have a window open.
    property bool showRunningIndicators: true

    property int iconSize: 40
    property int spacing: 6
    property int padding: 8
    property int margin: 10

    // Desktop entry ids. Empty falls back to the launcher favourites.
    property list<string> pinnedApps: [
        "kitty",
        "brave-browser",
        "org.gnome.Nautilus",
        "dev.zed.Zed"
    ]
}
