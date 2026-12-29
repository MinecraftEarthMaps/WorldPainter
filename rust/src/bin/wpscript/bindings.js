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
    function loadBitmap(path, channel) {
        const b = call("heightMap", path, channel);
        b.handle = __lease(b.index);
        b.file = path;
        return b;
    }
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
    const terrainValues = call("terrainCatalog").trimEnd().split("\n").map((line,ordinal) => {
        const [key,label] = line.split("\t");
        const index = key.startsWith("CUSTOM_") ? Number(key.slice(7))-1 : -1;
        return Object.freeze({
            name: () => key, ordinal: () => ordinal, getName: () => label, toString: () => key,
            isCustom: () => index >= 0,
            getCustomTerrainIndex() {
                if (index < 0) throw new Error("Not a custom terrain");
                return index;
            }
        });
    });
    const Terrain = Object.fromEntries(terrainValues.map(v => [v.name(),v]));
    Terrain.values = () => terrainValues.slice();
    Terrain.valueOf = key => {
        if (!Object.hasOwn(Terrain,key) || typeof Terrain[key] === "function") throw new Error("Unknown terrain " + key);
        return Terrain[key];
    };
    Terrain.CUSTOM_TERRAIN_COUNT = 96;
    Terrain.getCustomTerrain = i => Terrain.valueOf("CUSTOM_"+(Number(i)+1));
    class Point {
        constructor(x=0,y=0) { this.x=Number(x); this.y=Number(y); }
        getX() { return this.x; }
        getY() { return this.y; }
        translate(dx,dy) { this.x+=dx; this.y+=dy; }
    }
    const coordinates = (x,y) => typeof x === "object" ? [Number(x.x),Number(x.y)] : [Number(x),Number(y)];
    const populate = wrapLayer(call("getLayer", null, "Populate", null));
    function dimension(world, id) {
        const finish = (dir,x,y,sediment) => invoke("finish", String(dir), [x,y,Number(sediment)]);
        const invoke = (method, ...args) => call("dimension", world, id, method, ...args);
        if (!invoke("exists")) return null;
        const setWater = __waterWriter(world,id);
        const api = {
            finish,
            setWaterLevelAt(x,y,z) {
                const error = typeof x === "object" ? setWater(Number(x.x), Number(x.y), Number(y))
                    : setWater(Number(x), Number(y), Number(z));
                if (error) throw new Error(error);
            },
            getMinHeight: () => invoke("getMinHeight"),
            getMaxHeight: () => invoke("getMaxHeight"),
            getAnchor: () => ({dim:id < 0 ? ~id : id, invert:id < 0, role:"DETAIL", id:0,
                defaults: name => invoke("defaultSettings",name)}),
            getWorld: () => worldObjects.get(world),
            getLayerSettings(layer) {
                const name = layer.getName();
                const data = invoke("getLayerSettings",name);
                if (!data) return null;
                return name === "Resources" ? new ResourceSettings(data) : new CaveSettings(data);
            },
            setLayerSettings: (layer,settings) => invoke("setLayerSettings",layer.getName(),settings?.data ?? null),
            getExportSettings() {
                const settings = invoke("getExportSettings");
                return settings && new JavaExportSettings(...settings.modes, ...settings.flags);
            },
            setExportSettings: settings => invoke("setExportSettings", settings),
            forestFloor: (dir,x,y) => invoke("forestFloor", String(dir), [x,y]),
            getCeilingHeight: () => invoke("getCeilingHeight"),
            getIntHeightAt: (x,y,missing=-2147483648) => invoke("getIntHeightAt",...coordinates(x,y),Number(missing)),
            getAutoBiome: (x,y,missing=-1) => invoke("getAutoBiome",...coordinates(x,y),Number(missing)),
            getTerrainAt(x,y) {
                const ordinal = invoke("getTerrainAt",...coordinates(x,y));
                return ordinal == null ? null : terrainValues[ordinal];
            },
            getFloodedCount: (x,y,r,lava) => invoke("getFloodedCount",Number(x),Number(y),Number(r),!!lava),
            getSeed: () => BigInt(invoke("getSeed")),
            getMinecraftSeed: () => BigInt(invoke("getMinecraftSeed")),
            setMinecraftSeed: seed => invoke("setMinecraftSeed", String(seed)),
            isPopulate: () => invoke("isPopulate"),
            setPopulate: value => invoke("setPopulate", value),
            clearLayerData(layer) {
                if (layer === populate) invoke("clearPopulate");
                else invoke("clearLayer", layer.index);
            }
        };
        for (const method of ["getHeightAt","getRawHeightAt","getWaterLevelAt","getSlope","isTilePresent"]) {
            api[method] = (x,y) => invoke(method,...coordinates(x,y));
        }
        for (const method of ["setHeightAt","setRawHeightAt","setTerrainAt"]) {
            api[method] = (x,y,v) => {
                const value = typeof x === "object" ? y : v;
                return invoke(method,...coordinates(x,y),method === "setTerrainAt" ? value.ordinal() : Number(value));
            };
        }
        for (const method of ["getLayerValueAt","setLayerValueAt","getBitLayerValueAt","setBitLayerValueAt","getBitLayerCount","getDistanceToEdge"]) {
            api[method] = (layer,x,y,v) => {
                const value = typeof x === "object" ? y : v;
                return invoke(method,layer.index,...coordinates(x,y),method === "setBitLayerValueAt" ? !!value : Number(value));
            };
        }
        for (const key of ["lowestX","highestX","lowestY","highestY","width","height","tileCount"]) {
            api["get"+key[0].toUpperCase()+key.slice(1)] = () => invoke("extent")[key];
        }
        for (const [prefix,key] of [["Raw","raw"],["","height"],["Int","integer"]]) {
            api["get"+prefix+"HeightRange"] = () => invoke("ranges")[key];
            api["getLowest"+prefix+"Height"] = () => invoke("ranges")[key][0];
            api["getHighest"+prefix+"Height"] = () => invoke("ranges")[key][1];
        }
        return api;
    }
    const worlds = new WeakMap();
    const worldObjects = new Map();
    function wrapWorld({index, name}) {
        const dimensions = new Map();
        const world = {getName: () => name, getDimension(id) {
            if (typeof id === "object") id = id.invert ? ~id.dim : id.dim;
            id = Number(id);
            if (!dimensions.has(id)) dimensions.set(id, dimension(index,id));
            return dimensions.get(id);
        }};
        world.getPlatform = () => {
            const id = call("dimension", index, 0, "getPlatform");
            return platforms.find(p => p.id === id) ?? null;
        };
        worlds.set(world, index);
        worldObjects.set(index, world);
        return world;
    }
    function wrapLayer(layer) {
        layer.getName = () => layer.name;
        layer.getDataSize = () => layer.size;
        layer.setThickness = n => call("layerProperty", layer.index, "thickness", Number(n));
        layer.setEdgeWidth = n => call("layerProperty", layer.index, "edgeWidth", Number(n));
        return layer;
    }
    function createFilter() {
        const steps = [];
        const builder = operation("createFilter", [], () => ({
            steps: steps.slice(),
            setDimension(d) { this.dimension = d; },
            and(other) {
                if (!other.mask) throw new Error("Unsupported combined filter");
                return {steps:this.steps, mask:other.mask, dimension:this.dimension};
            }
        }));
        const names = ["aboveLevel", "belowLevel", "feather", "withValue", "orHigher", "orLower",
            "aboveDegrees", "belowDegrees", "inSelection", "outsideSelection"];
        for (const prefix of ["onlyOn", "exceptOn"]) {
            for (const kind of ["Terrain","Layer","Biome","AutoBiome","AutoBiomes","Water","Land"]) {
                names.push(prefix + kind);
            }
        }
        for (const key of names) {
            builder[key] = value => {
                const isLayer = key.endsWith("Layer");
                steps.push([key, value == null || isLayer ? null : Number(value), isLayer ? value.index : null]);
                return builder;
            };
        }
        return builder;
    }
    function mapping(operationName, source) {
        const req = {mode: "set", dimension: 0, filter: [], ranges: [], colours: [], shift: [0, 0], scale: 100};
        if (source == null) throw new Error("No data source specified");
        let mask;
        if (operationName === "applyLayer") req.layer = source.index;
        if (operationName === "applyTerrain") {
            req.mode = "terrain";
            req.value = Number(source);
        }
        const builder = operation(operationName, [], () => {
            if (operationName === "applyHeightMap") req.image = source.handle();
            req.mask = mask && [mask[0].handle(), mask[1], mask[2]];
            return call("mapping", req);
        });
        const next = fn => (...args) => { fn(...args); return builder; };
        builder.toWorld = next(world => { req.world = worlds.get(world); });
        builder.applyToLayer = next(layer => {
            req.layer = layer.index;
            if (req.mode === "terrain") req.mode = "set";
        });
        builder.applyToTerrain = next(() => { req.layer = null; req.mode = "terrain"; });
        ["Surface", "Nether", "End"].forEach((key, i) => {
            builder["applyTo" + key] = next(() => { req.dimension = i; });
            builder["applyTo" + key + "Ceiling"] = next(() => { req.dimension = ~i; });
        });
        builder.setAlways = next(() => { req.mode = "set"; });
        builder.setWhenHigher = next(() => { req.mode = "higher"; });
        builder.setWhenLower = next(() => { req.mode = "lower"; });
        builder.shift = next((x,y) => { req.shift = [Number(x), Number(y)]; });
        builder.scale = next(n => { req.scale = Number(n); });
        builder.withFilter = next(filter => {
            mask = filter?.mask;
            req.filter = filter?.steps ?? [];
        });
        let lo = 0, hi = 0, colour = null;
        builder.fromLevel = builder.fromLevels = next((a,b = a) => {
            if (req.colours.length) throw new Error("Cannot mix grey scale and colour mapping");
            lo = Number(a);
            hi = Number(b);
        });
        builder.fromColour = next((...channels) => {
            if (channels.length === 3) channels.unshift(255);
            if (channels.length !== 4 || channels.some(n => n < 0 || n > 255)) throw new Error("Invalid colour");
            colour = channels.reduce((packed, n) => packed * 256 + Number(n), 0);
        });
        function assign(value) {
            if (colour == null) req.ranges.push([lo,hi,value,value]);
            else {
                req.colours.push([colour,value]);
                colour = null;
            }
        }
        builder.toLevel = next(n => {
            req.value = Number(n);
            assign(req.value);
        });
        builder.toTerrain = next(n => assign(Number(n)));
        builder.toLevels = next((a,b) => {
            if (colour != null) throw new Error("Cannot map a colour to a range");
            req.ranges.push([lo,hi,Number(a),Number(b)]);
        });
        return builder;
    }
    globalThis.wp = {
        createFilter,
        applyHeightMap: map => mapping("applyHeightMap", map),
        applyLayer: layer => mapping("applyLayer", layer),
        applyTerrain: terrain => mapping("applyTerrain", terrain),
        getLayer: () => operation("getLayer", ["fromFile","withName","fromWorld"], o =>
            wrapLayer(call("getLayer", worlds.get(o.fromWorld), o.withName, o.fromFile))),
        getTerrain: () => operation("getTerrain", ["fromFile"], o => {
            const material = call("getTerrain", o.fromFile);
            material.getName = () => material.name;
            return material;
        }),
        installCustomTerrain: terrain => operation("installCustomTerrain", ["inSlot","toWorld"], o =>
            terrain.material
                ? call("installSimple", worlds.get(o.toWorld), terrain.name, terrain.material, Number(o.inSlot ?? 0))
                : call("installTerrain", worlds.get(o.toWorld), terrain.index, Number(o.inSlot ?? 0))),
        commandLine: true, checkGoCalled,
        // Only GUI ScriptingContext exposes an interrupt source. The command
        // line process uses normal OS signal termination.
        isInterrupted: () => false,
        checkForInterrupt() { if (this.isInterrupted()) throw new Error("Interrupted"); },
        getBiomeId: () => operation("getBiomeId", ["fromWorld","withName"], o =>
            call("biomeId",worlds.get(o.fromWorld),o.withName)),
        mergeWorld: () => operation("mergeWorld", [], () => {
            throw new Error("WorldPainter MergeWorldOp has no implemented merge operation");
        }),
        getVersion: () => __version,
        get version() { return __version; },
        getMapFormat: () => operation("getMapFormat", ["withId", "withName"], ({withId, withName}) => {
            if (withId != null && withName != null) throw new Error("Both name and id set");
            if (withId == null && withName == null) throw new Error("name or id not set");
            const platform = platforms.find(p => withId != null ? p.id === withId : p.displayName.toLowerCase() === withName.toLowerCase());
            if (!platform) throw new Error("Unknown map format " + (withId ?? withName));
            return platform;
        }),
        getWorld: () => operation("getWorld", ["fromFile"], o => wrapWorld(call("getWorld", o.fromFile))),
        saveWorld: world => operation("saveWorld", ["toFile"], o => {
            if (o.toFile == null) throw new Error("Missing project filename");
            call("saveWorld", worlds.get(world), String(o.toFile));
        }),
        exportWorld: world => operation("exportWorld", ["toDirectory"], o => call("exportWorld", worlds.get(world), o.toDirectory)),
        createWorld() {
            let image;
            const opts = {};
            const builder = operation("createWorld", [], () => {
                if (!image) throw new Error("heightMap not set");
                const name = image.getName().replace(/\.[^.]*$/, "");
                return wrapWorld(call("createWorld", image.index, name, {...opts, imageFile:image.file}));
            });
            builder.fromHeightMap = value => { image = value; return builder; };
            builder.withMapFormat = format => { opts.platform = format.id; return builder; };
            for (const key of ["scale", "withWaterLevel", "withLowerBuildLimit", "withUpperBuildLimit"]) {
                builder[key] = value => { opts[key] = Number(value); return builder; };
            }
            for (const key of ["shift", "fromLevels", "toLevels"]) {
                builder[key] = (a, b) => {
                    if (key !== "shift" && opts[key]) throw new Error("Only one mapped range supported, for now");
                    opts[key] = [Number(a), Number(b)];
                    return builder;
                };
            }
            return builder;
        },
        getHeightMap() {
            let channel;
            const builder = operation("getHeightMap", ["fromFile"], o => {
                const b = loadBitmap(o.fromFile, channel);
                return Object.assign(b, {
                    getName: () => b.name,
                    getClass: () => ({getDeclaredField(name) {
                        if (name !== "image") throw new Error("Unknown field " + name);
                        return {setAccessible() {}, get: map => map};
                    }}),
                    getRaster: () => ({getSamples(x,y,w,h,band,buf) {
                        if (band !== 0) throw new Error("Only the height channel is available");
                        buf ??= new Int32Array(w*h);
                        for (let row = 0; row < h; row++) {
                            const values = __samples(b.index, x, y+row, w);
                            if (!values) throw new RangeError("Invalid sample bounds");
                            buf.set(values, row*w);
                        }
                        return buf;
                    }}),
                    getWidth: () => b.width,
                    getHeight: (x, y) => x === undefined ? b.height : call("sample", b.index, Number(x), Number(y)),
                    getBitDepth: () => b.bitDepth,
                    getColour: (x,y) => call("colour",b.index,Number(x),Number(y)),
                    getRange: () => (b.range ??= call("range",b.index)).slice(),
                    getMinHeight: () => b.limits[0],
                    getMaxHeight: () => b.limits[1],
                    getChannel: () => b.channel,
                    getImageFile: () => new File(b.file),
                    hasAlpha: () => b.alpha,
                    isSigned: () => b.limits[0] < 0,
                    isFloatingPoint: () => b.floating,
                    isRepeat: () => false,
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
        listFiles() {
            const files = call("listFiles", this.path);
            return files && files.map(path => new File(path));
        }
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
    const System = {getenv: key => call("getenv", key), gc: () => __gc()};
    class Color {
        constructor(r,g,b) { this.rgb = g == null ? r : (r << 16) | (g << 8) | b; }
    }
    const Material = {
        get(name, properties, ...rest) {
            if (typeof properties === "string") {
                const pairs = [properties, ...rest];
                properties = {};
                for (let i=0; i<pairs.length; i+=2) properties[pairs[i]] = String(pairs[i+1]);
            }
            return {name, properties: properties ?? {}, getName: () => name};
        }
    };
    Material["get(java.lang.String,java.util.Map)"] = Material.get;
    const MixedMaterial = {create(name, material) {
        return {name, material, getName: () => name};
    }};
    // Plants.ALL_PLANTS indices are persisted in PlantLayer.settings.
    const plantNames = call("plantNames");
    const Plants = {ALL_PLANTS: plantNames.map(name => ({name}))};
    plantNames.forEach((name, i) => { Plants[name] = Plants.ALL_PLANTS[i]; });
    class PlantSettings {
        constructor() { this.occurrence = this.growthFrom = this.growthTo = 0; }
    }
    PlantSettings.class = {getDeclaredField(name) {
        if (!["occurrence","growthFrom","growthTo"].includes(name)) throw new Error("Unknown plant field " + name);
        return {setAccessible() {}, setShort(o,n) { o[name] = n << 16 >> 16; }, setInt(o,n) { o[name] = n | 0; }};
    }};
    class PlantLayer {
        constructor(name,description,paint) {
            this.config = {name, description, paint, onlyOnValidBlocks:true, generateFarmland:true, settings:[]};
            this.sync();
        }
        sync() { this.index = call("plantLayer", this.index, this.config); }
        getName() { return this.config.name; }
        getDataSize() { return DataSize.BIT; }
        setOnlyOnValidBlocks(value) { this.config.onlyOnValidBlocks = value; this.sync(); }
        isOnlyOnValidBlocks() { return this.config.onlyOnValidBlocks; }
        setGenerateFarmland(value) { this.config.generateFarmland = value; this.sync(); }
        isGenerateFarmland() { return this.config.generateFarmland; }
        setExportIndex(value) { this.config.exportIndex = value; this.sync(); }
        getExportIndex() { return this.config.exportIndex ?? null; }
        setSettings(i,value) {
            if (i < 0 || i >= plantNames.length) throw new RangeError("Invalid plant index");
            this.config.settings[i] = value;
            this.sync();
        }
        getSettings(i) { return this.config.settings[i] ?? null; }
    }
    class CaveSettings {
        constructor(data) { this.data = data; }
        clone() { return new CaveSettings({...this.data}); }
        isFloodWithLava() { return this.data.lava; }
        setFloodWithLava(value) { this.data.lava = Boolean(value); }
        getWaterLevel() { return this.data.water; }
        setWaterLevel(value) { this.data.water = Number(value); }
    }
    class ResourceSettings {
        constructor(data) { this.data = data; }
        static defaultSettings(platform,anchor,min,max) {
            return new ResourceSettings(anchor.defaults("Resources"));
        }
        clone() {
            return new ResourceSettings({...this.data, rows:this.data.rows.map(row => ({...row}))});
        }
        getMaterials() {
            const rows = this.data.rows;
            return {size: () => rows.length, [Symbol.iterator]: () => rows.values(), iterator() {
                let i=0;
                return {hasNext: () => i<rows.length, next: () => rows[i++]};
            }};
        }
        row(material) {
            const row = this.data.rows.find(r => material.state ? r.state === material.state : r.name === material.name);
            if (!row) throw new Error("Unknown resource material " + material.name);
            return row;
        }
        getMinimumLevel() { return this.data.minimum; }
        setMinimumLevel(n) { this.data.minimum = Number(n); }
        getMinLevel(m) { return this.row(m).min; }
        setMinLevel(m,n) { this.row(m).min = Number(n); }
        getMaxLevel(m) { return this.row(m).max; }
        setMaxLevel(m,n) { this.row(m).max = Number(n); }
        getChance(m) { return this.row(m).chance; }
        setChance(m,n) { this.row(m).chance = Number(n); }
        getSeedOffset(m) { return BigInt(this.row(m).offset); }
    }
    class JavaExportSettings {
        constructor(...args) {
            if (args.length === 0) args = ["DROP","DROP","LEAVE_FLOATING","LEAVE_FLOATING","LEAVE_FLOATING",
                true,true,true,true,true,false,false,true];
            if (args.length !== 13 || (args[10] && !args[9])) throw new Error("Invalid JavaExportSettings");
            this.modes = args.slice(0,5);
            this.flags = args.slice(5);
        }
    }
    ["Water","Lava","Sand","Gravel","Cement"].forEach((name,i) => {
        JavaExportSettings.prototype["get"+name+"Mode"] = function() { return this.modes[i]; };
    });
    ["FlowWater","FlowLava","CalculateSkyLight","CalculateBlockLight","CalculateLeafDistance",
        "RemoveFloatingLeaves","MakeAllLeavesPersistent","RemovePlants"].forEach((name,i) => {
        JavaExportSettings.prototype["is"+name] = function() { return this.flags[i]; };
    });
    class ArrayList extends Array {
        add(value) { this.push(value); return true; }
        get(i) { return this[i]; }
        isEmpty() { return this.length === 0; }
        size() { return this.length; }
        clear() { this.length = 0; }
    }
    class HashMap extends Map {
        get(key) { return super.get(key) ?? null; }
        put(key,value) { const old = this.get(key); this.set(key,value); return old; }
    }
    class Point3i {
        constructor(x,y,z) { Object.assign(this,{x,y,z}); }
    }
    const Integer = {TYPE:"int", valueOf: n => Number(n) | 0};
    const WPObject = {
        ATTRIBUTE_OFFSET:"offset", ATTRIBUTE_RANDOM_ROTATION:"randomRotation",
        ATTRIBUTE_NEEDS_FOUNDATION:"needsFoundation", ATTRIBUTE_EXTEND_FOUNDATION:"extendFoundation",
        ATTRIBUTE_SPAWN_IN_WATER:"spawnInWater", ATTRIBUTE_SPAWN_ON_WATER:"spawnOnWater",
        ATTRIBUTE_UNDERGROUND_MODE:"undergroundMode", ATTRIBUTE_VERTICAL_OFFSET:"verticalOffset",
        ATTRIBUTE_COLLISION_MODE:"collisionMode", ATTRIBUTE_LEAF_DECAY_MODE:"leafDecay",
        ATTRIBUTE_FREQUENCY:"frequency", ATTRIBUTE_MANAGE_WATERLOGGED:"manageWaterlogged",
        COLLISION_MODE_SOLID:2, LEAF_DECAY_NO_CHANGE:1
    };
    class Model {
        constructor(file) { this.path = file.path; this.attributes = {}; }
        setAttribute(key,value) {
            if (!key) throw new Error("Unknown WPObject attribute");
            if (key === "offset") this.offset = value && [value.x,value.y,value.z];
            else if (value == null) delete this.attributes[key];
            else this.attributes[key] = Number(value);
        }
    }
    class Bo2ObjectTube {
        constructor(name, objects) { this.name = name; this.objects = objects; }
        static load(name,files) {
            return new Bo2ObjectTube(name, Array.from(files, file => new Model(file)));
        }
        getName() { return this.name; }
        getAllObjects() { return this.objects; }
    }
    class Bo2Layer {
        constructor(provider, description, paint) {
            this.provider = provider;
            this.config = {name:provider.name, density:20, gridX:1, gridY:1, randomDisplacement:0};
            const models = Array.from(new Set(provider.objects));
            const indices = new Map(models.map((model,i) => [model,i]));
            const order = Array.from(provider.objects, model => indices.get(model));
            this.index = call("objectLayer",null,this.config,models,order);
        }
        getName() { return this.config.name; }
        getDataSize() { return DataSize.NIBBLE; }
        getObjectProvider() { return this.provider; }
    }
    for (const name of ["Density","GridX","GridY","RandomDisplacement","ExportIndex"]) {
        const key = name[0].toLowerCase()+name.slice(1);
        Bo2Layer.prototype["get"+name] = function() { return this.config[key] ?? null; };
        Bo2Layer.prototype["set"+name] = function(value) {
            this.config[key] = value == null ? null : Number(value);
            call("objectLayer", this.index, this.config);
        };
    }
    const types = new Map([
        ["org.pepsoft.worldpainter.layers.exporters.ResourcesExporter$ResourcesExporterSettings", ResourceSettings],
        ["java.util.ArrayList", ArrayList],
        ["java.util.HashMap", HashMap],
        ["javax.vecmath.Point3i", Point3i],
        ["java.lang.Integer", Integer],
        ["org.pepsoft.worldpainter.platforms.JavaExportSettings", JavaExportSettings],
        ["org.pepsoft.worldpainter.objects.WPObject", WPObject],
        ["org.pepsoft.worldpainter.layers.Bo2Layer", Bo2Layer],
        ["org.pepsoft.worldpainter.layers.bo2.Bo2ObjectTube", Bo2ObjectTube],
        ["org.pepsoft.worldpainter.plugins.CustomObjectManager", {getInstance: () => ({loadObject: file => new Model(file)})}],
        ["org.pepsoft.worldpainter.Terrain", Terrain],
        ["java.awt.Point",Point],
        ["org.mcearthmaps.ForestFloor", {apply(d, ...args) { d.forestFloor(...args); }}],
        ["java.awt.Color", Color],
        ["java.util.Arrays", {asList: items => items}],
        ["org.pepsoft.minecraft.Material", Material],
        ["org.pepsoft.worldpainter.MixedMaterial", MixedMaterial],
        ["org.pepsoft.worldpainter.layers.plants.Plants", Plants],
        ["org.pepsoft.worldpainter.layers.plants.PlantLayer", PlantLayer],
        ["org.pepsoft.worldpainter.layers.plants.PlantLayer$PlantSettings", PlantSettings],
        ["java.io.File", File],
        ["java.nio.file.Files", {readString: path => call("readString", path)}],
        ["java.lang.System", System],
        ["org.pepsoft.worldpainter.Configuration", Configuration],
        ["org.pepsoft.worldpainter.layers.Populate", {INSTANCE: populate}],
        // The native exporter constructs its per-seed mesa palette synchronously.
        ["org.mcearthmaps.WorldPainterSupport", {treeSlopeFilter(directory, x, y) {
            const image = loadBitmap(directory + "/tree_slope_allowed.tif", null);
            return {mask: [image, x, y]};
        }, finish(d, ...args) {
            d.finish(...args);
        }, seed(d) {
            if (d.getSeed() !== 326n) throw new Error("Unexpected terrain seed");
            d.setMinecraftSeed(326);
            this.prepareExport(d);
        }, prepareExport(d) {
            if (!d) throw new Error("Missing export dimension");
        }}]
    ]);
    for (const name of ["Resources","Caves","Caverns","Chasms","Frost","Void"]) {
        types.set("org.pepsoft.worldpainter.layers."+name, {INSTANCE:wrapLayer(call("getLayer",null,name,null))});
    }
    globalThis.java = {lang: {System, Integer, reflect: {Array: {
        newInstance(type, n) {
            if (type !== "int") throw new Error("Unsupported array type " + type);
            return new Int32Array(n);
        }
    }}}, io: {File}};
    globalThis.Java = {type(name) {
        if (!types.has(name)) throw new Error("No native binding for " + name);
        return types.get(name);
    }};
})();
