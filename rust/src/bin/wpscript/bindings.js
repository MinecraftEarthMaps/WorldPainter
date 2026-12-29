// SPDX-License-Identifier: GPL-3.0-or-later
// ScriptingTool bindings for trusted scripts. Keep handles inside the host.
globalThis.argc = argv.length;
globalThis.arguments = argv.slice(1);
globalThis.print = (...args) => __print(args.join(" "));
globalThis.DataSize = Object.fromEntries(["BIT", "NIBBLE", "BYTE", "BIT_PER_CHUNK", "NONE"].map(k => [k, k]));
(() => {
    const call = (...args) => {
        const response = JSON.parse(__invoke(JSON.stringify(args)));
        if ("error" in response) throw new Error(response.error);
        return response.value;
    };
    const platforms = [
        ["mcregion", "Minecraft 1.1 (MCRegion)"],
        ["anvil", "Minecraft 1.2 - 1.12"],
        ["anvil.1.13", "Minecraft 1.15 - 1.16"],
        ["anvil.1.17", "Minecraft 1.17"],
        ["anvil.1.18", "Minecraft 1.18"],
        ["anvil.1.19", "Minecraft 1.19 - 1.20.4"],
        ["anvil.1.20.5", "Minecraft 1.20.5 - 1.21.10"],
        ["anvil.1.21.11", "Minecraft 1.21.11"],
        ["anvil.26.1", "Minecraft 26.1 or later"]
    ].map(([id, displayName]) => ({id: "org.pepsoft." + id, displayName, toString(){return displayName;}}));
    let pending = null;
    function checkGoCalled(name) {
        if (pending !== null) throw new Error("You forgot to invoke go() on the " + pending + "() operation");
        pending = name;
    }
    function operation(name, setters, run) {
        checkGoCalled(name);
        const options = {};
        const builder = {go() { pending = null; return run(options); }};
        for (const method of setters) builder[method] = function(value) { options[method] = value; return this; };
        return builder;
    }
    const populate = {getName: () => "Populate", getDataSize: () => DataSize.BIT_PER_CHUNK};
    function dimension(world, id) {
        const invoke = (method, ...args) => call("dimension", world, id, method, ...args);
        if (!invoke("exists")) return null;
        return {
            getSeed: () => BigInt(invoke("getSeed")),
            getMinecraftSeed: () => BigInt(invoke("getMinecraftSeed")),
            setMinecraftSeed: seed => invoke("setMinecraftSeed", String(seed)),
            isPopulate: () => invoke("isPopulate"),
            setPopulate: value => invoke("setPopulate", value),
            clearLayerData(layer) {
                if (layer !== populate) throw new Error("Unsupported layer");
                invoke("clearPopulate");
            }
        };
    }
    const worlds = new WeakMap();
    function loadWorld(file) {
        const {index, name} = call("getWorld", file);
        const world = {getName: () => name, getDimension: id => dimension(index, id)};
        worlds.set(world, index);
        return world;
    }
    globalThis.wp = {
        commandLine: true, checkGoCalled,
        getVersion: () => __version,
        get version() { return __version; },
        getMapFormat: () => operation("getMapFormat", ["withId", "withName"], ({withId, withName}) => {
            if (withId != null && withName != null) throw new Error("Both name and id set");
            if (withId == null && withName == null) throw new Error("name or id not set");
            const platform = platforms.find(p => withId != null ? p.id === withId : p.displayName.toLowerCase() === withName.toLowerCase());
            if (!platform) throw new Error("Unknown map format " + (withId ?? withName));
            return platform;
        }),
        getWorld: () => operation("getWorld", ["fromFile"], o => loadWorld(o.fromFile)),
        exportWorld: world => operation("exportWorld", ["toDirectory"], o => call("exportWorld", worlds.get(world), o.toDirectory)),
        getHeightMap() {
            let channel;
            const builder = operation("getHeightMap", ["fromFile"], o => {
                const b = call("heightMap", o.fromFile, channel);
                return Object.assign(b, {
                    getName: () => b.name,
                    getWidth: () => b.width,
                    getHeight: (x, y) => x === undefined ? b.height : call("sample", b.index, Number(x), Number(y)),
                    getBitDepth: () => b.bitDepth,
                    getExtent: () => ({x: 0, y: 0, width: b.width, height: b.height})
                });
            });
            ["Red","Green","Blue"].forEach((color, i) => {
                builder["select" + color + "Channel"] = function() { channel = i; return builder; };
            });
            return builder;
        },
    };
    class File {
        constructor(path, child) { this.path = child == null ? String(path) : path + "/" + child; }
        getName() { return this.path.split(/[\\/]/).pop(); }
        isFile() { return call("isFile", this.path); }
        getCanonicalPath() { return call("canonical", this.path); }
        toString() { return this.path; }
        toPath() { return this.path; }
    }
    const Configuration = {
        load(file) {
            const {index, subsurface} = call("config", file.path);
            return {index, getDefaultTerrainAndLayerSettings: () => ({getSubsurfaceMaterial: () => subsurface})};
        },
        setInstance: config => call("selectConfig", config.index)
    };
    const System = {getenv: key => call("getenv", key)};
    const types = new Map([
        ["java.io.File", File],
        ["java.nio.file.Files", {readString: path => call("readString", path)}],
        ["java.lang.System", System],
        ["org.pepsoft.worldpainter.Configuration", Configuration],
        ["org.pepsoft.worldpainter.layers.Populate", {INSTANCE: populate}],
        // The native exporter constructs its per-seed mesa palette synchronously.
        ["org.mcearthmaps.WorldPainterSupport", {prepareExport(d) {
            if (!d) throw new Error("Missing export dimension");
        }}]
    ]);
    globalThis.java = {lang: {System}, io: {File}};
    globalThis.Java = {type(name) {
        if (!types.has(name)) throw new Error("No native binding for " + name);
        return types.get(name);
    }};
})();
