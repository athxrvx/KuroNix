pragma Singleton

import qs.config
import qs.utils
import Quickshell
import QtQuick

Searcher {
    id: root

    function launch(entry: var): void {
        // Keep launched apps outside KuroShell's service cgroup. Home Manager
        // activation restarts the shell, and systemd otherwise kills all of
        // its child apps (including Firefox) with it.
        if (entry.runInTerminal)
            Quickshell.execDetached({
                command: ["systemd-run", "--user", "--scope", "--collect", "--quiet", "--", ...Config.general.apps.terminal, `${Quickshell.shellDir}/assets/wrap_term_launch.sh`, ...entry.command],
                workingDirectory: entry.workingDirectory
            });
        else
            Quickshell.execDetached({
                command: ["systemd-run", "--user", "--scope", "--collect", "--quiet", "--", ...entry.command],
                workingDirectory: entry.workingDirectory
            });
    }

    function isFavourite(app: var): bool {
        return Strings.testRegexList(Config.launcher.favouriteApps || [], app.id || "");
    }

    function isHidden(app: var): bool {
        return Strings.testRegexList(Config.launcher.hiddenApps || [], app.id || "");
    }

    // Apply the launcher preferences from the settings app: hidden apps are
    // dropped entirely, favourites float to the top, the rest sort by name.
    function applyUserPreferences(apps: list<var>): list<var> {
        return apps
            .filter(app => !root.isHidden(app))
            .sort((a, b) => {
                const aFav = root.isFavourite(a);
                const bFav = root.isFavourite(b);
                if (aFav !== bFav)
                    return aFav ? -1 : 1;
                return a.name.localeCompare(b.name);
            });
    }

    function search(search: string): list<var> {
        const prefix = Config.launcher.specialPrefix;

        if (search.startsWith(`${prefix}i `)) {
            keys = ["id", "name"];
            weights = [0.9, 0.1];
        } else if (search.startsWith(`${prefix}c `)) {
            keys = ["categories", "name"];
            weights = [0.9, 0.1];
        } else if (search.startsWith(`${prefix}d `)) {
            keys = ["desc", "name"];
            weights = [0.9, 0.1];
        } else if (search.startsWith(`${prefix}e `)) {
            keys = ["execString", "name"];
            weights = [0.9, 0.1];
        } else if (search.startsWith(`${prefix}w `)) {
            keys = ["wmClass", "name"];
            weights = [0.9, 0.1];
        } else if (search.startsWith(`${prefix}g `)) {
            keys = ["genericName", "name"];
            weights = [0.9, 0.1];
        } else if (search.startsWith(`${prefix}k `)) {
            keys = ["keywords", "name"];
            weights = [0.9, 0.1];
        } else {
            keys = ["name"];
            weights = [1];

            if (!search.startsWith(`${prefix}t `)) {
                const results = query(search).map(e => e.modelData);
                return root.applyUserPreferences(results
                    .filter(app => !search.trim() || app.name.toLowerCase().includes(search.trim().toLowerCase())));
            }
        }

        const term = search.slice(prefix.length + 2);
        const results = query(term).map(e => e.modelData);
        if (search.startsWith(`${prefix}t `))
            return root.applyUserPreferences(results.filter(a => a.runInTerminal));
        return root.applyUserPreferences(results
            .filter(app => !term.trim() || keys.some(key => {
                const field = key === "desc" ? "comment" : key === "wmClass" ? "startupClass" : key;
                const value = app[field];
                const text = Array.isArray(value) ? value.join(" ") : String(value ?? "");
                return text.toLowerCase().includes(term.trim().toLowerCase());
            })));
    }

    function selector(item: var): string {
        return keys.map(k => item[k]).join(" ");
    }

    list: variants.instances
    useFuzzy: Config.launcher.useFuzzy.apps

    Variants {
        id: variants

        model: [...DesktopEntries.applications.values].sort((a, b) => a.name.localeCompare(b.name))

        QtObject {
            required property var modelData
            readonly property string id: modelData.id || ""
            readonly property string name: modelData.name || ""
            readonly property string desc: modelData.comment || ""
            readonly property string execString: modelData.execString || ""
            readonly property string wmClass: modelData.startupClass || ""
            readonly property string genericName: modelData.genericName || ""
            readonly property string categories: (modelData.categories || []).join(" ")
            readonly property string keywords: (modelData.keywords || []).join(" ")
        }
    }
}
