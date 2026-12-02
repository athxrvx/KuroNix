pragma ComponentBehavior: Bound

import qs.components
import qs.config
import qs.services
import Quickshell
import Quickshell.Widgets
import QtQuick

Item {
    id: root

    readonly property int iconSize: Config.dock.iconSize
    readonly property int padding: Config.dock.padding

    readonly property var apps: {
        const all = [...DesktopEntries.applications.values];
        const find = id => all.find(entry => entry.id === id) ?? DesktopEntries.heuristicLookup(id);

        let ids = Config.dock.pinnedApps ?? [];
        let entries = ids.map(find).filter(entry => entry);
        if (entries.length === 0)
            entries = (Config.launcher.favouriteApps ?? []).map(find).filter(entry => entry);

        // Drop duplicates while keeping the configured order.
        const seen = new Set();
        return entries.filter(entry => {
            if (seen.has(entry.id))
                return false;
            seen.add(entry.id);
            return true;
        });
    }

    function isRunning(entry: var): bool {
        if (!Config.dock.showRunningIndicators || !Niri.niriAvailable)
            return false;

        const ids = [entry.id, entry.startupClass]
            .filter(id => id)
            .map(id => String(id).toLowerCase());

        return (Niri.windows ?? []).some(win => ids.includes(String(win.app_id ?? "").toLowerCase()));
    }

    implicitWidth: row.implicitWidth + padding * 2
    implicitHeight: row.implicitHeight + padding * 2

    StyledRect {
        anchors.fill: parent

        radius: Appearance.rounding.full
        color: Colours.tPalette.m3surfaceContainerHigh
        border.width: 1
        border.color: Colours.layer(Colours.palette.m3outlineVariant, 1)
    }

    Row {
        id: row

        anchors.centerIn: parent
        spacing: Config.dock.spacing

        Repeater {
            model: root.apps

            delegate: Item {
                id: appItem

                required property var modelData

                width: root.iconSize
                height: root.iconSize

                StateLayer {
                    radius: Appearance.rounding.small

                    onClicked: Apps.launch(appItem.modelData)
                }

                IconImage {
                    anchors.centerIn: parent

                    implicitSize: Math.round(root.iconSize * 0.68)
                    source: Quickshell.iconPath(appItem.modelData.icon, "application-x-executable")
                }

                StyledRect {
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: 2

                    visible: root.isRunning(appItem.modelData)
                    implicitWidth: 4
                    implicitHeight: 4
                    radius: Appearance.rounding.full
                    color: Colours.palette.m3primary
                }
            }
        }
    }
}
