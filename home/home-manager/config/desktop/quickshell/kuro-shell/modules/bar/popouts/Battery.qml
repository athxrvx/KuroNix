pragma ComponentBehavior: Bound

import qs.components
import qs.components.controls
import qs.services
import qs.config
import Quickshell
import Quickshell.Services.UPower
import Quickshell.Io
import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: root

    spacing: Appearance.spacing.sm
    implicitWidth: Math.min(Config.bar.sizes.batteryWidth, 380)

    readonly property var battery: UPower.displayDevice
    property string powerDrawValue: "—"
    readonly property bool discharging: battery.state === UPowerDeviceState.Discharging
        || battery.state === UPowerDeviceState.PendingDischarge
        || UPower.onBattery
        || battery.changeRate < 0

    onDischargingChanged: {
        if (discharging)
            refreshPowerDraw();
        else
            powerDrawValue = "—";
    }

    function formatSeconds(seconds: int, fallback: string): string {
        if (seconds <= 0)
            return fallback;
        const hours = Math.floor(seconds / 3600);
        const minutes = Math.floor((seconds % 3600) / 60);
        if (hours > 0 && minutes > 0)
            return qsTr("%1h %2m").arg(hours).arg(minutes);
        if (hours > 0)
            return qsTr("%1h").arg(hours);
        if (minutes > 0)
            return qsTr("%1m").arg(minutes);
        return qsTr("<1m");
    }

    function refreshPowerDraw(): void {
        if (powerSampler.running || !battery.isLaptopBattery || !discharging)
            return;
        powerSampler.running = true;
    }

    readonly property string powerReadScript: [
        'total=0',
        'found=0',
        'for dir in /sys/class/power_supply/*; do',
        '  [ -r "$dir/type" ] && [ "$(cat "$dir/type")" = "Battery" ] || continue',
        '  [ "$(cat "$dir/status" 2>/dev/null)" = "Discharging" ] || continue',
        '  if [ -r "$dir/power_now" ]; then',
        '    raw=$(cat "$dir/power_now")',
        '    watts=$(awk -v n="$raw" "BEGIN { print n / 1000000 }")',
        '  elif [ -r "$dir/current_now" ] && [ -r "$dir/voltage_now" ]; then',
        '    current=$(cat "$dir/current_now"); voltage=$(cat "$dir/voltage_now")',
        '    watts=$(awk -v c="$current" -v v="$voltage" "BEGIN { print c * v / 1000000000000 }")',
        '  else',
        '    continue',
        '  fi',
        '  total=$(awk -v a="$total" -v b="$watts" "BEGIN { print a + b }")',
        '  found=1',
        'done',
        '[ "$found" = 1 ] || exit 1',
        'printf "%.1f\\n" "$total"'
    ].join("\n")

    function degradationToString(reason: int): string {
        switch (reason) {
        case PerformanceDegradationReason.HighTemperature:
            return qsTr("The device is too hot");
        case PerformanceDegradationReason.LapDetected:
            return qsTr("The device is on a lap");
        default:
            return qsTr("Unknown reason");
        }
    }

    Process {
        id: powerSampler
        command: ["sh", "-c", root.powerReadScript]
        stdout: StdioCollector {
            onStreamFinished: {
                if (!root.discharging) {
                    root.powerDrawValue = "—";
                    return;
                }
                const watts = Number.parseFloat(text.trim());
                root.powerDrawValue = Number.isFinite(watts) ? qsTr("%1 W").arg(watts.toFixed(1)) : "—";
            }
        }
        onExited: exitCode => {
            if (exitCode !== 0)
                root.powerDrawValue = "—";
        }
    }

    Timer {
        interval: 2000
        repeat: true
        running: root.discharging && root.battery.isLaptopBattery
        onTriggered: root.refreshPowerDraw()
    }

    Component.onCompleted: refreshPowerDraw()

    ColumnLayout {
        Layout.fillWidth: true
        Layout.topMargin: Appearance.padding.xs
        spacing: Appearance.spacing.md

        // Battery state.
        ColumnLayout {
            spacing: 0

            StyledText {
                text: qsTr("Battery")
                color: Colours.palette.m3onSurfaceVariant
                font.pointSize: Appearance.font.size.labelMedium
            }

            StyledText {
                text: root.battery.isLaptopBattery ? `${Math.round(root.battery.percentage * 100)}%` : "—"
                font.family: Appearance.font.family.mono
                font.pointSize: Appearance.font.size.titleMedium
                font.weight: 600
            }
        }

        Rectangle {
            Layout.fillWidth: true
            implicitHeight: 1
            color: Colours.palette.m3outlineVariant
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Appearance.spacing.lg

            Metric {
                Layout.fillWidth: true
                title: qsTr("Power draw")
                value: root.powerDrawValue
            }

            Rectangle {
                Layout.fillHeight: true
                implicitWidth: 1
                color: Colours.palette.m3outlineVariant
            }

            Metric {
                Layout.fillWidth: true
                title: root.discharging ? qsTr("Remaining") : qsTr("Until charged")
                value: root.discharging
                    ? root.formatSeconds(root.battery.timeToEmpty, "—")
                    : root.formatSeconds(root.battery.timeToFull, "—")
            }
        }

        // Power profile picker; TuneD is the authority, Ohman syncs into it.
        StyledRect {
            Layout.fillWidth: true
            Layout.topMargin: Appearance.spacing.xs
            implicitHeight: 50
            radius: Appearance.rounding.large
            color: Qt.alpha(Colours.palette.m3onSurface, 0.05)

            // Selection highlight slides between the three slots.
            StyledRect {
                id: highlight

                readonly property int index: ["power-saver", "balanced", "performance"].indexOf(TunedPowerProfile.current)
                readonly property real cellWidth: Math.max(0, (modes.width - modes.spacing * 2) / 3)

                visible: index >= 0
                x: modes.x + index * (cellWidth + modes.spacing)
                y: modes.y
                width: cellWidth
                height: modes.height
                radius: Appearance.rounding.normal
                color: Qt.alpha(Colours.palette.m3onSurface, 0.18)

                Behavior on x {
                    Anim {}
                }
            }

            RowLayout {
                id: modes

                anchors.fill: parent
                anchors.margins: Appearance.padding.xs
                spacing: Appearance.spacing.sm

                ProfileChoice {
                    Layout.fillWidth: true
                    profile: "power-saver"
                    icon: "energy_savings_leaf"
                }

                ProfileChoice {
                    Layout.fillWidth: true
                    profile: "balanced"
                    icon: "balance"
                }

                ProfileChoice {
                    Layout.fillWidth: true
                    profile: "performance"
                    icon: "rocket_launch"
                }
            }

            StyledBusyIndicator {
                anchors.centerIn: parent
                running: TunedPowerProfile.applying
                visible: running
            }
        }

        // Ohman is the mode authority; this just opens it.
        RowLayout {
            Layout.fillWidth: true
            Layout.topMargin: Appearance.spacing.xs
            spacing: Appearance.spacing.sm

            Rectangle {
                implicitWidth: 6
                implicitHeight: 6
                rotation: 45
                color: Colours.palette.m3primary
            }

            StyledText {
                text: "OMEN"
                color: Colours.palette.m3onSurfaceVariant
                font.family: Appearance.font.family.mono
                font.pointSize: Appearance.font.size.labelMedium
                font.letterSpacing: 1.5
            }

            Item {
                Layout.fillWidth: true
            }

            StyledRect {
                implicitWidth: 26
                implicitHeight: 26
                radius: Appearance.rounding.normal
                color: Colours.palette.m3surfaceContainerHigh

                MaterialIcon {
                    anchors.centerIn: parent
                    text: "open_in_new"
                    color: Colours.palette.m3onSurfaceVariant
                    font.pointSize: Appearance.font.size.bodySmall
                }

                StateLayer {
                    radius: Appearance.rounding.normal
                    onClicked: Quickshell.execDetached(["ohman"])
                }
            }
        }
    }

    StyledText {
        Layout.fillWidth: true
        visible: !!TunedPowerProfile.error
        text: TunedPowerProfile.error
        color: Colours.palette.m3error
        font.pointSize: Appearance.font.size.bodySmall
        wrapMode: Text.Wrap
    }

    Loader {
        Layout.fillWidth: true
        Layout.topMargin: Appearance.spacing.md
        active: PowerProfiles.degradationReason !== PerformanceDegradationReason.None
        asynchronous: true
        visible: active
        sourceComponent: StyledRect {
            implicitHeight: warningLayout.implicitHeight + Appearance.padding.md * 2
            color: Colours.palette.m3errorContainer
            radius: Appearance.rounding.normal

            ColumnLayout {
                id: warningLayout
                anchors.fill: parent
                anchors.margins: Appearance.padding.md
                spacing: Appearance.spacing.xs

                RowLayout {
                    MaterialIcon {
                        text: "warning"
                        color: Colours.palette.m3onErrorContainer
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: qsTr("Performance degraded")
                        color: Colours.palette.m3onErrorContainer
                        font.weight: 600
                    }
                }

                StyledText {
                    Layout.fillWidth: true
                    text: root.degradationToString(PowerProfiles.degradationReason)
                    color: Colours.palette.m3onErrorContainer
                    font.pointSize: Appearance.font.size.bodySmall
                }
            }
        }
    }

    component Metric: ColumnLayout {
        required property string title
        required property string value

        spacing: 0

        StyledText {
            text: parent.title
            color: Colours.palette.m3onSurfaceVariant
            font.pointSize: Appearance.font.size.labelMedium
            elide: Text.ElideRight
        }

        StyledText {
            text: parent.value
            font.family: Appearance.font.family.mono
            font.pointSize: Appearance.font.size.bodyLarge
            font.weight: 500
            elide: Text.ElideRight
        }
    }

    component ProfileChoice: StyledRect {
        id: choice
        required property string profile
        required property string icon
        readonly property bool selected: TunedPowerProfile.isCurrent(profile)
        readonly property bool available: TunedPowerProfile.isSupported(profile)

        implicitWidth: 46
        implicitHeight: 40
        radius: Appearance.rounding.normal
        opacity: choice.available ? 1 : 0.55

        MaterialIcon {
            anchors.centerIn: parent
            text: choice.icon
            color: choice.selected ? Colours.palette.m3onSurface : Colours.palette.m3onSurfaceVariant
            font.pointSize: Appearance.font.size.titleMedium
        }

        StateLayer {
            radius: Appearance.rounding.normal
            disabled: !choice.available || TunedPowerProfile.applying
            onClicked: TunedPowerProfile.set(choice.profile)
        }
    }
}
