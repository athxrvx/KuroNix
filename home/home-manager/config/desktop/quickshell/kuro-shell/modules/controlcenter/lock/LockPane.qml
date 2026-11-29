pragma ComponentBehavior: Bound

import ".."
import "../components"
import qs.components
import qs.components.controls
import qs.components.effects
import qs.components.containers
import qs.services
import qs.config
import Quickshell
import Quickshell.Widgets
import QtQuick
import QtQuick.Layouts

Item {
    id: root

    required property Session session

    property bool recolourLogo: Config.lock.recolourLogo ?? false
    property bool enableFprint: Config.lock.enableFprint ?? true
    property int maxFprintTries: Config.lock.maxFprintTries ?? 3

    anchors.fill: parent

    function saveConfig() {
        Config.lock.recolourLogo = root.recolourLogo;
        Config.lock.enableFprint = root.enableFprint;
        Config.lock.maxFprintTries = root.maxFprintTries;
        Config.markDirty("lock");
    }

    ClippingRectangle {
        id: lockClippingRect

        anchors.fill: parent
        anchors.margins: Appearance.padding.md
        anchors.leftMargin: 0
        anchors.rightMargin: Appearance.padding.md

        radius: lockBorder.innerRadius
        color: "transparent"

        Loader {
            id: lockLoader

            anchors.fill: parent
            anchors.margins: Appearance.padding.xl + Appearance.padding.md
            anchors.leftMargin: Appearance.padding.xl
            anchors.rightMargin: Appearance.padding.xl

            sourceComponent: lockContentComponent
        }
    }

    InnerBorder {
        id: lockBorder

        leftThickness: 0
        rightThickness: Appearance.padding.md
    }

    Component {
        id: lockContentComponent

        StyledFlickable {
            id: lockFlickable

            readonly property var rootPane: root
            flickableDirection: Flickable.VerticalFlick
            contentHeight: lockLayout.height

            StyledScrollBar.vertical: StyledScrollBar {
                flickable: lockFlickable
            }

            ColumnLayout {
                id: lockLayout

                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                spacing: Appearance.spacing.sm

                readonly property var rootPane: lockFlickable.rootPane
                readonly property bool allExpanded: layoutSection.expanded && authSection.expanded

                RowLayout {
                    spacing: Appearance.spacing.md

                    StyledText {
                        text: qsTr("Lock Screen")
                        font.pointSize: Appearance.font.size.titleMedium
                        font.weight: 500
                    }

                    Item {
                        Layout.fillWidth: true
                    }

                    IconButton {
                        icon: lockLayout.allExpanded ? "unfold_less" : "unfold_more"
                        type: IconButton.Text
                        label.animate: true

                        onClicked: {
                            const expand = !lockLayout.allExpanded;
                            layoutSection.expanded = expand;
                            authSection.expanded = expand;
                        }
                    }
                }

                CollapsibleSection {
                    id: layoutSection

                    title: qsTr("Appearance")
                    description: qsTr("Lock screen appearance options")
                    expanded: true
                    showBackground: true

                    ColumnLayout {
                        spacing: Appearance.spacing.sm
                        Layout.fillWidth: true

                        SwitchRow {
                            label: qsTr("Tint avatar with colour scheme")
                            checked: root.recolourLogo
                            onToggled: checked => {
                                root.recolourLogo = checked;
                                root.saveConfig();
                            }
                        }
                    }
                }

                CollapsibleSection {
                    id: authSection

                    title: qsTr("Authentication")
                    description: qsTr("Configure fingerprint reader and authentication behaviour")
                    expanded: true
                    showBackground: true

                    ColumnLayout {
                        spacing: Appearance.spacing.sm
                        Layout.fillWidth: true

                        SwitchRow {
                            label: qsTr("Fingerprint unlock")
                            checked: root.enableFprint
                            onToggled: checked => {
                                root.enableFprint = checked;
                                root.saveConfig();
                            }
                        }

                        SectionContainer {
                            contentSpacing: Appearance.spacing.lg

                            SliderInput {
                                Layout.fillWidth: true

                                label: qsTr("Max fingerprint attempts")
                                value: root.maxFprintTries
                                from: 1
                                to: 10
                                stepSize: 1
                                validator: IntValidator { bottom: 1; top: 10 }
                                formatValueFunction: val => Math.round(val).toString()
                                parseValueFunction: text => parseInt(text)

                                onValueModified: newValue => {
                                    root.maxFprintTries = Math.round(newValue);
                                    root.saveConfig();
                                }
                            }
                        }
                    }
                }

            }
        }
    }
}
