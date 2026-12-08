pragma ComponentBehavior: Bound

import qs.services
import qs.components
import qs.config
import qs.utils
import QtQuick
import QtQuick.Layouts

Item {
    id: root

    required property var workspace
    property bool popupActive: (Niri.wsContextAnchor === root) || (Niri.wsContextAnchor === workspace) || (Niri.wsContextType === "workspaces")
    readonly property bool active: workspace.activeWsId === workspace.ws
    // Empty, unfocused workspaces render as a dim hollow ring instead of a
    // filled dot (shapes display mode).
    readonly property bool hollowDot: !active && !workspace.isOccupied
    readonly property bool defaultDot: !active && (workspace.isOccupied
        ? Config.bar.workspaces.occupiedLabel.trim() === ""
        : Config.bar.workspaces.label.trim() === "◦")
    readonly property color fgColour: Config.bar.workspaces.occupiedBg || workspace.isOccupied || active
        ? Colours.palette.m3onSurface
        : Colours.layer(Colours.palette.m3outlineVariant, 2)
    readonly property list<int> focusedShapeList: [MaterialShape.Pentagon, MaterialShape.Clover4Leaf, MaterialShape.Sunny, MaterialShape.Arrow]

    // Upstream Caelestia picks a new random shape whenever a workspace gains
    // focus; unfocused workspaces use square for occupied and circle for empty.
    function updateShape(): void {
        if (Config.bar.workspaces.displayType !== "shapes")
            return;

        const shape = indicator.item as MaterialShape;
        if (!shape)
            return;

        if (active)
            shape.shape = focusedShapeList[Math.floor(Math.random() * focusedShapeList.length)];
        else
            shape.shape = Qt.binding(() => workspace.isOccupied ? MaterialShape.Square : MaterialShape.Circle);
    }

    Layout.alignment: Qt.AlignLeft | Qt.AlignTop
    Layout.preferredHeight: Config.bar.sizes.innerWidth - Appearance.padding.xs * 2

    implicitWidth: Config.bar.sizes.innerWidth - Appearance.padding.xs * 2 + (popupActive ? Config.bar.workspaces.windowContextWidth : 0)
    Behavior on implicitWidth {
        Anim {
            easing.bezierCurve: Appearance.anim.curves.emphasized
        }
    }

    z: popupActive ? 90 : 0

    onActiveChanged: updateShape()
    Component.onCompleted: updateShape()

    RowLayout {
        id: content

        anchors.left: parent.left
        spacing: Appearance.padding.xs

        Item {
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: Config.bar.sizes.innerWidth - Appearance.padding.xs * 2
            Layout.preferredHeight: Config.bar.sizes.innerWidth - Appearance.padding.xs * 2

            Loader {
                id: indicator

                anchors.centerIn: parent
                sourceComponent: {
                    const mode = Config.bar.workspaces.displayType;
                    if (mode === "text")
                        return textComponent;
                    if (mode === "icons")
                        return iconComponent;
                    return shapeComponent;
                }

                onItemChanged: root.updateShape()
            }

            Component {
                id: shapeComponent

                MaterialShape {
                    implicitSize: Config.bar.sizes.innerWidth - Appearance.padding.xs * 2

                    hollow: root.hollowDot
                    color: root.fgColour
                    opacity: root.hollowDot ? 0.6 : 1.0
                    scale: (root.active ? 2 / 3 : workspace.isOccupied ? 1 / 3 : 1 / 4) * (Config.bar.workspaces.shapeScale ?? 1)

                    animationDuration: Appearance.anim.durations.expressiveDefaultSpatial * Appearance.anim.durations.scale
                    animationEasing: Easing.OutBack

                    Behavior on color {
                        CAnim {}
                    }

                    Behavior on scale {
                        Anim {}
                    }
                }
            }

            Component {
                id: textComponent

                Item {
                    anchors.fill: parent

                    // Draw the default inactive markers as centered shapes. Text glyphs
                    // have font-dependent side bearings, so their visible dots drift.
                    StyledRect {
                        anchors.centerIn: parent
                        visible: root.defaultDot
                        implicitWidth: workspace.isOccupied ? 8 : 7
                        implicitHeight: implicitWidth
                        radius: Appearance.rounding.full
                        color: workspace.isOccupied
                            ? (Config.bar.workspaces.occupiedBg ? Colours.palette.m3onSurface : Colours.palette.m3primary)
                            : "transparent"
                        border.width: workspace.isOccupied ? 0 : 1
                        border.color: Colours.palette.m3onSurfaceVariant
                    }

                    StyledText {
                        id: glyph

                        anchors.centerIn: parent
                        width: parent.width
                        height: parent.height
                        visible: !root.defaultDot

                        animate: true
                        // Workspace markers are glyphs; use a fixed-width font so
                        // proportional UI font side bearings cannot shift their ink.
                        font.family: Appearance.font.family.mono
                        text: {
                            const wsName = Niri.getWorkspaceNameByIndex(root.workspace.index) || (root.workspace.ws);
                            const label = Config.bar.workspaces.label || root.workspace.ws;
                            const occupiedLabel = Config.bar.workspaces.occupiedLabel || label;
                            const activeLabel = Config.bar.workspaces.activeLabel || (workspace.isOccupied ? occupiedLabel : label);
                            return active ? activeLabel : workspace.isOccupied ? occupiedLabel : label;
                        }

                        color: root.fgColour
                        opacity: workspace.isOccupied || active ? 1.0 : 0.35
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                    }
                }
            }

            Component {
                id: iconComponent

                MaterialIcon {
                    fill: 1
                    grade: 25
                    text: {
                        const name = Niri.getWorkspaceNameByIndex(root.workspace.index) || String(root.workspace.ws);
                        if (name.startsWith("special:"))
                            return Icons.getSpecialWsIcon(name);
                        return name.length > 0 ? name[0].toUpperCase() : String(root.workspace.ws);
                    }
                    color: root.fgColour
                    opacity: active || workspace.isOccupied ? 1 : 0.5
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter

                    Behavior on color {
                        CAnim {}
                    }
                }
            }
        }

        Loader {
            active: root.popupActive
            sourceComponent: StyledText {
                color: root.fgColour

                font.family: Appearance.font.family.mono
                text: Niri.getWorkspaceNameByIndex(root.workspace.index) || "Workspace " + (root.workspace.index + 1)
            }
        }
        z: 1
    }

    Interaction {
        id: interactionArea
    }

    // --------------------------
    // Interaction / Drag Handling
    // --------------------------
    component Interaction: StateLayer {
        id: mouseArea

        anchors.fill: root
        acceptedButtons: Qt.LeftButton
        cursorShape: (Qt.PointingHandCursor)
        pressAndHoldInterval: Appearance.anim.durations.small

        radius: Appearance.rounding.small

        hoverEnabled: true

        onClicked: mouse => {
            if (mouse.button === Qt.LeftButton) {
                const wsArrayIndex = root.workspace.index + root.workspace.groupOffset;
                if (Niri.focusedWorkspaceIndex !== wsArrayIndex)
                    Niri.switchToWorkspaceByIndex(wsArrayIndex);
                return;
            }
        }
    }
}
