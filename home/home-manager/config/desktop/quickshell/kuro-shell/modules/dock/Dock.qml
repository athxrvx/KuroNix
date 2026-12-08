pragma ComponentBehavior: Bound

import qs.components
import qs.components.containers
import qs.config
import qs.services
import Quickshell
import Quickshell.Wayland
import QtQuick

Variants {
    model: Quickshell.screens

    Scope {
        id: scope

        required property ShellScreen modelData

        StyledWindow {
            id: win

            screen: scope.modelData
            name: "dock"
            WlrLayershell.layer: WlrLayer.Overlay
            WlrLayershell.exclusionMode: ExclusionMode.Ignore
            WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
            color: "transparent"

            anchors.top: true
            anchors.right: true

            visible: Config.dock.enabled

            implicitWidth: dock.implicitWidth + Config.dock.margin
            implicitHeight: dock.implicitHeight + Config.dock.margin

            readonly property bool fullscreen: Config.dock.hideOnFullscreen && (Niri.focusedWindow?.is_fullscreen ?? false)
            property bool hovered: false
            readonly property bool shown: !fullscreen && (!Config.dock.autoHide || hovered)

            function reveal(): void {
                hideTimer.stop();
                hovered = true;
            }

            function scheduleHide(): void {
                if (Config.dock.autoHide)
                    hideTimer.restart();
            }

            // While hidden only the hot edge at the top of the screen accepts
            // input, so the rest of the dock area stays click-through.
            mask: Region {
                x: 0
                y: 0
                width: win.width
                height: win.shown ? win.height : (win.fullscreen ? 0 : Config.dock.triggerHeight)
            }

            Timer {
                id: hideTimer

                interval: Config.dock.hideDelay
                onTriggered: win.hovered = false
            }

            Item {
                anchors.fill: parent

                HoverHandler {
                    onHoveredChanged: {
                        if (hovered)
                            win.reveal();
                        else
                            win.scheduleHide();
                    }
                }
            }

            DockContent {
                id: dock

                anchors.right: parent.right
                anchors.rightMargin: Config.dock.margin
                y: win.shown ? Config.dock.margin : -implicitHeight - Config.dock.margin
                opacity: win.shown ? 1 : 0

                Behavior on y {
                    Anim {
                        duration: Appearance.anim.durations.normal
                        easing.bezierCurve: win.shown ? Appearance.anim.curves.emphasizedDecel : Appearance.anim.curves.emphasizedAccel
                    }
                }

                Behavior on opacity {
                    Anim {
                        duration: Appearance.anim.durations.small
                    }
                }
            }
        }
    }
}
