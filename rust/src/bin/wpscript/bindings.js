// SPDX-License-Identifier: GPL-3.0-or-later
// ScriptingTool bindings for trusted scripts. Keep handles inside the host.
globalThis.argc = argv.length;
globalThis.arguments = argv.slice(1);
globalThis.print = (...args) => __print(args.map(String).join(" "));
(() => {
    const seedId=Symbol("seedId");
    const runFilterMapping=__runFilterMapping;
    delete globalThis.__runFilterMapping;
    const terminate=__exit;
    delete globalThis.__exit;
    function exit(status) { terminate(status|0); }
    globalThis.exit=globalThis.quit=exit;
    const attributes=__attributeBindings();
    delete globalThis.__attributeBindings;
    const {AttributeKey}=attributes;
    const call = (...args) => {
        const response = JSON.parse(__invoke(JSON.stringify(args)));
        if ("error" in response) {
            if (args[0]==="getLayer" && args[2]!=null)
                throw new ScriptException(...projectIO.assetError("layer",args[2],response.error));
            if (args[0]==="getTerrain")
                throw new ScriptException(...projectIO.assetError("terrain",args[1],response.error));
            if (args[0]==="saveWorld" && !/^(Destination directory |Access denied to destination directory |Could not (delete|move) )/.test(response.error)) {
                const cause=projectIO.ioError(new Error(response.error));
                throw new ScriptException("I/O error saving file (message: "+cause.getMessage()+")",cause);
            }
            if (["mapping","validateMapping","getWorld","getLayer","getTerrain","biomeId","createWorld","exportWorld","saveWorld","heightMap"].includes(args[0]))
                throw new ScriptException(response.error);
            throw new Error(response.error);
        }
        return response.value;
    };
    // Nashorn for each enumerates values, including inherited enumerable
    // properties of script objects and the values of Java maps.
    Object.defineProperty(globalThis,"__wpEach",{value:function*(value) {
        if (value == null) return;
        if (value instanceof Map) { yield* value.values(); return; }
        if (value instanceof TileView || value instanceof HashSet || value instanceof ArrayList || ArrayBuffer.isView(value)) {
            yield* value;
            return;
        }
        for (const key in value) yield value[key];
    }});
    function loadBitmap(path) {
        let b;
        try { b=call("heightMap",path); }
        catch (error) { throw projectIO.ioError(error); }
        if (b==null) return null;
        b.handle = __lease(b.index);
        b.file = path;
        return b;
    }
    function operation(name, setters, run) {
        const options = {};
        const builder = {go() {
            if (name==="getWorld" || name==="getTerrain" || name==="getHeightMap" ||
                (name==="getLayer" && options.fromFile!=null)) {
                const problem=call("sourceFileProblem",options.fromFile);
                if (problem) throw new ScriptException(problem);
            }
            return run(options);
        }};
        for (const method of setters) builder[method] = function(value) {
            if (name==="getHeightMap" && method==="fromFile" && value==null)
                throw new ScriptException("fileName may not be null");
            if (value!=null && ["withId","withName","fromFile","toFile","toDirectory"].includes(method))
                value=String(value);
            options[method]=value;
            return builder;
        };
        return builder;
    }
    class MissingCustomTerrainException extends Error {
        constructor(message,index) { super(message); this.index=index; }
        getIndex() { return this.index; }
        getMessage() { return this.message; }
    }
    const terrainIcons=new Map();
    function terrainIcon(key) {
        if (!terrainIcons.has(key)) {
            const image=call("terrainIcon",key);
            if (image) image.handle=__lease(image.index);
            terrainIcons.set(key,image ? BufferedImage.fromBitmap(image) : null);
        }
        return terrainIcons.get(key);
    }
    const terrainHash=__terrainHash;
    delete globalThis.__terrainHash;
    class CustomTerrainHelper {
        constructor(index) { this.index=index|0; }
        getClass() { return CustomTerrainHelper; }
        getCustomTerrainIndex() { return this.index; }
        getName() { return Terrain.getCustomMaterial(this.index)?.getName() ?? "Custom "+(this.index+1); }
        isConfigured() { return Terrain.isCustomMaterialConfigured(this.index); }
        getDefaultBiome() { return Terrain.getCustomMaterial(this.index).getBiome(); }
        getIcon(scheme) {
            const mix=Terrain.getCustomMaterial(this.index);
            return mix==null ? terrainIcon("unknown_pattern") : mix.getIcon(scheme);
        }
        getMaterial(seed,x,y,z,height,integer=Number.isInteger(z)) {
            z=integer ? z|0 : Math.fround(z);
            height|=0;
            if (integer ? ((z-height)|0)>0 : Math.fround(z-Math.fround(height))>=0.5) return Material.AIR;
            const mix=Terrain.getCustomMaterial(this.index);
            if (mix==null) throw new MissingCustomTerrainException("Custom terrain "+this.index+" not configured",this.index);
            return mix.getMaterial(seed,x,y,z);
        }
        getColour(seed,x,y,z,height,scheme,integer=Number.isInteger(z)) {
            const mix=Terrain.getCustomMaterial(this.index);
            if (mix==null) return 0xff00ff;
            return mix.getColour() ?? scheme.getColour(this.getMaterial(seed,x,y,z,height,integer));
        }
        "getMaterial(long,int,int,int,int)"(...args) { return this.getMaterial(...args,true); }
        "getMaterial(long,int,int,float,int)"(...args) { return this.getMaterial(...args,false); }
        "getColour(long,int,int,int,int,org.pepsoft.worldpainter.ColourScheme)"(...args) { return this.getColour(...args,true); }
        "getColour(long,int,int,float,int,org.pepsoft.worldpainter.ColourScheme)"(...args) { return this.getColour(...args,false); }
    }
    const [terrainCatalog,terrainLayers]=call("terrainCatalog");
    const terrainValues = terrainCatalog.trimEnd().split("\n").map((line,ordinal) => {
        const [key,label,biome,pick,description] = line.split("\t");
        const index = key.startsWith("CUSTOM_") ? Number(key.slice(7))-1 : -1;
        const helper=index<0 ? null : new CustomTerrainHelper(index);
        const fixed=terrainLayers[ordinal];
        let declared;
        function declaredLayers() {
            // Terrain.getAllMaterials uses the constructor fields even when
            // getMaterial is overridden. Such terrains declare STONE twice.
            return declared ??= fixed ? fixed.map(stateMaterial) : [Material.STONE,Material.STONE];
        }
        function getAllMaterials() {
            const [surface,below]=declaredLayers();
            return surface===below ? fixedSet(surface) : fixedSet(surface,below);
        }
        function getIcon(scheme) {
            return helper ? helper.getIcon(scheme) : terrainIcon(key.toLowerCase());
        }
        function getScaledIcon(size,scheme) {
            const icon=getIcon(scheme);
            size|=0;
            if (icon?.getWidth()===size) return icon;
            const result=new BufferedImage(size,size,BufferedImage.TYPE_INT_ARGB);
            if (icon) {
                const g=result.createGraphics();
                try {
                    g.setRenderingHint(RenderingHints.KEY_INTERPOLATION,RenderingHints.VALUE_INTERPOLATION_BICUBIC);
                    g.drawImage(icon,0,0,size,size,null);
                } finally { g.dispose(); }
            }
            return result;
        }
        let fixedSurface;
        function getSurfaceObject(platform,seed,x,y,waterBlocksAbove) {
            const depth=waterBlocksAbove|0;
            const named=!!platform?.capabilities.contains(Capability.NAME_BASED);
            const result=call("surfaceObject",String(seed),[ordinal,x|0,y|0,depth,named]);
            if (result==null) return null;
            // SNOW and NETHERLIKE each own a single GenericObject instance.
            if (typeof result==="string")
                return fixedSurface ??= new GenericObject(result,1,1,1,[result==="Snow" ? Material.SNOW : Material.FIRE]);
            const [plant,growth]=result;
            return Plants.ALL_PLANTS[plant].realise(growth,platform);
        }
        function sample(platform,seed,x,y,z,height,integer=Number.isInteger(z)) {
            if (helper) return helper.getMaterial(seed,x,y,z,height,integer);
            z=integer ? z|0 : Math.fround(z);
            height|=0;
            // The float overload delegates to the integer one after Math.round
            // except for MESA and custom terrains. Use Java int subtraction.
            const rounded=integer ? z : Math.max(-2147483648,Math.min(2147483647,Math.round(z)))|0;
            const dz=(rounded-height)|0;
            if (fixed) return dz>0 ? Material.AIR : declaredLayers()[dz===0 ? 0 : 1];
            if (key==="GRASS_PATH") {
                if (dz!==0) return Material.GRASS_BLOCK;
                return platform===DefaultPlugin.JAVA_MCREGION || platform===DefaultPlugin.JAVA_ANVIL ||
                    platform===DefaultPlugin.JAVA_ANVIL_1_15 ? Material.GRASS_PATH : Material.DIRT_PATH;
            }
            const state=call("sampleTerrain",String(seed),[ordinal,x|0,y|0,key==="MESA" ? z : rounded,height]);
            // RESOURCES and NETHERLIKE return active fluids. Named lookups
            // alone collapse these states onto stationary legacy IDs 9 and 11.
            if (state==="water[level=0]") return Material.WATER;
            if (state==="lava[level=0]") return Material.LAVA;
            return stateMaterial(state);
        }
        function colour(seed,x,y,z,height,platform,scheme,integer=Number.isInteger(z)) {
            if (helper) return helper.getColour(seed,x,y,z,height,scheme,integer);
            if (integer && key==="SNOW") return scheme.getColour(Material.SNOW);
            return scheme.getColour(sample(platform,seed,x,y,z,height,integer));
        }
        return Object.freeze({
            name: () => key, ordinal: () => ordinal, hashCode:()=>terrainHash(ordinal), toString: () => label,
            getMaterial:sample, getColour:colour, getSurfaceObject, getAllMaterials,
            getDescription:()=>description, getIcon, getScaledIcon,
            "getMaterial(org.pepsoft.worldpainter.Platform,long,int,int,int,int)":(...args)=>sample(...args,true),
            "getMaterial(org.pepsoft.worldpainter.Platform,long,int,int,float,int)":(...args)=>sample(...args,false),
            "getColour(long,int,int,int,int,org.pepsoft.worldpainter.Platform,org.pepsoft.worldpainter.ColourScheme)":(...args)=>colour(...args,true),
            "getColour(long,int,int,float,int,org.pepsoft.worldpainter.Platform,org.pepsoft.worldpainter.ColourScheme)":(...args)=>colour(...args,false),
            getName: () => helper ? helper.getName() : label,
            getDefaultBiome: () => helper ? helper.getDefaultBiome() : Number(biome),
            isConfigured: () => !helper || helper.isConfigured(),
            pick: Number(pick),
            isCustom: () => index >= 0,
            getCustomTerrainIndex() {
                if (index < 0) throw new Error("Not a custom terrain");
                return index;
            }
        });
    });
    const Terrain = Object.fromEntries(terrainValues.map(v => [v.name(),v]));
    Terrain.VALUES = Object.freeze(call("terrainPalette").map(i => terrainValues[i]));
    function terrainIndex(value) {
        const i = Number(value);
        if (!Number.isInteger(i) || i < 0 || i >= Terrain.VALUES.length) throw new Error("Invalid terrain index " + value);
        return i;
    }
    Terrain.values = () => terrainValues.slice();
    Terrain.valueOf = key => {
        if (typeof Terrain[key]?.ordinal !== "function") throw new Error("Unknown terrain " + key);
        return Terrain[key];
    };
    Terrain.PICK_LIST = Object.freeze(terrainValues.filter(t => t.pick >= 0).sort((a,b) => a.pick-b.pick));
    Terrain.getConfiguredValues = () => Terrain.PICK_LIST.concat(Terrain.VALUES
        .filter(t => t.isCustom() && t.isConfigured())
        .sort((a,b) => a.getName() < b.getName() ? -1 : a.getName() > b.getName() ? 1 : 0));
    Terrain.CUSTOM_TERRAIN_COUNT = 96;
    const customMaterials = Array(Terrain.CUSTOM_TERRAIN_COUNT).fill(null);
    function customSlot(i) {
        i=Number(i);
        if (!Number.isInteger(i) || i<0 || i>=customMaterials.length) throw new RangeError("Invalid custom material index");
        return i;
    }
    Terrain.getCustomMaterial = i => customMaterials[customSlot(i)];
    Terrain.isCustomMaterialConfigured = i => Terrain.getCustomMaterial(i)!=null;
    Terrain.getConfiguredCustomMaterialCount = () => customMaterials.filter(m=>m!=null).length;
    Terrain.setCustomMaterial = (i,m) => {
        i=customSlot(i);
        if (m!=null && !(m instanceof MixedMaterial)) throw new TypeError("Expected MixedMaterial");
        if (customMaterials[i]===m) return;
        call("setCustomBiome",i,m?.getBiome() ?? -1);
        customMaterials[i]=m ?? null;
    };
    Terrain.getCustomTerrain = i => {
        i=Number(i);
        const terrain=Terrain.VALUES[i+(i<24 ? 47 : i<48 ? 52 : 54)];
        if (!terrain) throw new RangeError("Invalid custom terrain index");
        return terrain;
    };

    function visitLayerMaterials(layer,platform,visit) {
        if (layer instanceof Bo2Layer) {
            for (const object of layer.getObjectProvider().getAllObjects())
                visit(object,object.getAllMaterials());
        } else if (layer instanceof PlantLayer) {
            for (const plant of layer.getConfiguredPlants().keySet())
                visit(plant,plant.realise(plant.getMaxGrowth(),platform).getAllMaterials());
        }
    }
    class MaterialUtils {
        static gatherAllMaterials(world,platform) {
            const result=new HashSet();
            for (const mix of materialManager.getMaterials())
                for (const row of mix.getRows()) result.add(row.material);
            for (const dimension of world.getDimensions()) {
                for (const layer of dimension.getAllLayers(true))
                    visitLayerMaterials(layer,platform,(_,materials)=>result.addAll(materials));
                dimension.visitTiles().andDo(tile=>{
                    for (const terrain of tile.getAllTerrains()) result.addAll(terrain.getAllMaterials());
                });
                result.addAll(dimension.getSubsurfaceMaterial().getAllMaterials());
            }
            return result;
        }
        static gatherBlocksWithoutIds(world,platform) {
            const result=new HashMap();
            function record(name,description) {
                if (!result.has(name)) result.set(name,new HashSet());
                result.get(name).add(description);
            }
            function checkMix(mix,description) {
                if (mix==null) return;
                for (const {material} of mix.getRows())
                    if (material.blockType===-1) record(material.name,description);
            }
            for (const mix of materialManager.getMaterials()) checkMix(mix,"custom material "+mix.getName());
            for (const dimension of world.getDimensions()) {
                const layers=dimension.getAllLayers(true);
                layers.addAll(dimension.getMinimumLayers());
                for (const layer of layers) {
                    if (layer instanceof Bo2Layer || layer instanceof PlantLayer) {
                        const byName=new Map(), kind=layer instanceof PlantLayer ? "plant" : "object";
                        visitLayerMaterials(layer,platform,(object,materials)=>{
                            for (const material of materials) {
                                if (material.blockType!==-1) continue;
                                if (!byName.has(material.name)) byName.set(material.name,[]);
                                byName.get(material.name).push(object.getName());
                            }
                        });
                        for (const [name,names] of byName) {
                            const list=names.length<=3 ? names.join(", ") :
                                names.slice(0,2).join(", ")+" and "+(names.length-2)+" more";
                            record(name,kind+(names.length===1 ? " " : "s ")+list+" in layer "+layer.getName());
                        }
                    } else if (layer===builtins.get("Resources")) {
                        const settings=dimension.getLayerSettings(layer);
                        for (const material of settings.getMaterials()) {
                            if (settings.getChance(material)<=0) continue;
                            if (material.blockType===-1) record(material.name,"Resources layer");
                            else if (material===Material.GOLD_ORE && dimension.getAnchor().dim===1)
                                record(Material.NETHER_GOLD_ORE.name,"Resources layer");
                        }
                    } else if (layer instanceof UndergroundPocketsLayer) {
                        checkMix(layer.getMaterial(),"Custom Underground Pockets layer "+layer.getName());
                    } else if (layer instanceof GroundCoverLayer) {
                        checkMix(layer.getMaterial(),"Custom Ground Cover layer "+layer.getName());
                    } else if (layer instanceof tunnels.TunnelLayer) {
                        const description="Custom Cave/Tunnel layer "+layer.getName();
                        checkMix(layer.getFloorMaterial(),description);
                        checkMix(layer.getRoofMaterial(),description);
                        checkMix(layer.getWallMaterial(),description);
                    }
                }
            }
            return result;
        }
    }
    class Point {
        constructor(x=0,y=0) { this.x=Number(x); this.y=Number(y); }
        getX() { return this.x; }
        getY() { return this.y; }
        equals(other) { return other instanceof Point && other.x === this.x && other.y === this.y; }
        translate(dx,dy) { this.x+=dx; this.y+=dy; }
    }
    const coordinates = (x,y) => typeof x === "object" ? [Number(x.x),Number(x.y)] : [Number(x),Number(y)];
    const layerHandles = new Map();
    function readOnlyList(values) {
        return Object.freeze(ArrayList.from(values));
    }
    function local(n) {
        const i = Number(n);
        if (!Number.isInteger(i) || i < 0 || i >= 128) throw new RangeError("Invalid tile coordinate " + n);
        return i;
    }
    function checkArea(x,y,r) {
        if (Math.ceil(r) > Math.min(x,y,127-x,127-y))
            throw new RangeError("Requested area not contained entirely on tile");
    }
    const events=__tileEvents(fixedSet,()=>new HashSet());
    delete globalThis.__tileEvents;
    const undo=__undoBindings(events,attributes);
    delete globalThis.__undoBindings;
    const tileWriters=new WeakMap();
    function detach(tile,world,slot) {
        if (tile.d) {
            undo.detach(tile);
            events.remove(tile,tile.d);
        }
        const lease=__lease(slot,6);
        // The isolated grid shares the owning world's layer registry only.
        const id={dim:0,role:"DETACHED",invert:false,id:0,detached:slot};
        tile.d=dimension(world,id);
        tile.invoke=(method,...args)=>call("dimension",world,id,method,...args);
        tile.lease=lease;
        return tile;
    }
    function newTile(world,x,y,min,max,...factory) {
        world ??= call("tileRegistry");
        const tile=Object.assign(Object.create(Tile.prototype),{x:x|0,y:y|0});
        return detach(tile,world,call("newTile",world,[tile.x,tile.y,min|0,max|0],...factory));
    }
    class Tile {
        constructor(x,y,min,max) { return newTile(null,x,y,min,max); }
        getClass() { return Tile; }
        register(manager) { undo.registerTile(this,manager); }
        unregister() { undo.unregisterTile(this); }
        addListener(listener) { events.add(this,listener); }
        removeListener(listener) { events.remove(this,listener); }
        isEventsInhibited() { return !!this.inhibited; }
        inhibitEvents() { this.inhibited=(this.inhibited ?? 0)+1; }
        releaseEvents() {
            if (!this.inhibited) throw new Error("Events not inhibited");
            if (--this.inhibited===0) events.release(this);
        }
        transform(t) {
            if (t.isScaling()) throw new Error("Scaling tiles not supported");
            const [wi]=dimensionIds.get(this.d);
            garden.flush(wi);
            const [slot,x,y] = this.invoke("tileTransform",[this.x,this.y,t.turns,t.dx,t.dy]);
            garden.refresh(wi);
            const copy = Object.assign(Object.create(Tile.prototype),{x,y});
            return detach(copy,dimensionIds.get(this.d)[0],slot);
        }
        equals(other) { return other instanceof Tile && other.x===this.x && other.y===this.y; }
        hashCode() { return (Math.imul(17,119+this.x)+this.y)|0; }
        toString() { return "Tile[x="+this.x+",y="+this.y+"]"; }
        getActiveLayers(x,y) {
            const active=new ArrayList(this.getLayersAt(x,y)?.keys());
            const bit=l=>l.size==="BIT" || l.size==="BIT_PER_CHUNK";
            active.sort((a,b)=>Number(bit(b))-Number(bit(a)));
            return active;
        }
        getX() { return this.x; }
        getY() { return this.y; }
        getMinHeight() { return this.invoke("tileLimits",this.x,this.y)[0]; }
        getMaxHeight() { return this.invoke("tileLimits",this.x,this.y)[1]; }
        setMinMaxHeight(min,max,transform) {
            undo.edit(this.d,this.x,this.y);
            this.inhibitEvents();
            try {
                if (this.invoke("tileSetLimits",this.x,this.y,[min|0,max|0,
                        transform.isIdentity()?null:[transform.factor,transform.translation]])) {
                    events.notify(this,"heightMapChanged");
                    events.notify(this,"waterLevelChanged");
                }
            } finally { this.releaseEvents(); }
        }
        getAllTerrains() { return terrainSet(this.invoke("tileTerrains",this.x,this.y)); }
        getHighestWaterLevel() { return this.invoke("tileHighestWater",this.x,this.y); }
        getLayersAt(x,y) { return this.d.getLayersAt(this.x*128+local(x),this.y*128+local(y)); }
        getLayers(extra) {
            const layers = this.invoke("tileLayers",this.x,this.y,extra == null ? [] : Array.from(extra,l => l.index)).map(wrapLayer);
            return extra == null ? readOnlyList(layers) : new ArrayList(layers);
        }
        hasLayer(l) { return this.invoke("tileHasLayer",l.index,this.x,this.y); }
        containsOneOf(...layers) { return layers.flat().some(l => this.hasLayer(l)); }
        clearLayerData(l,y,excluded) {
            if (arguments.length===1) {
                if (undo.tracked(this.d) && !this.hasLayer(l)) return;
                undo.edit(this.d,this.x,this.y,l.size==="BIT" || l.size==="BIT_PER_CHUNK" ? 8 : 16);
                if (this.invoke("tileClearLayer",l.index,this.x,this.y)) events.notify(this,"layerDataChanged",l);
            } else {
                undo.edit(this.d,this.x,this.y,24);
                const changed=this.invoke("tileClearCell",this.x*128+local(l),this.y*128+local(y),
                    excluded==null?[]:Array.from(excluded,layer=>layer.index));
                for (const layer of events.orderedLayers(changed.map(wrapLayer))) events.notify(this,"layerDataChanged",layer);
            }
        }
        setBitLayerValue(l,x,y,v) {
            if (arguments.length===1) {
                if (platformBindings.bundled) throw new TypeError("Expected a layer, x, y and value");
                undo.edit(this.d,this.x,this.y,8);
                this.invoke("tileFillBits",l.index,this.x,this.y);
                events.notify(this,"layerDataChanged",l);
            } else tileWriters.get(this.d)(this,"setBitLayerValueAt",this.x*128+local(x),this.y*128+local(y),v,l);
        }
    }
    Tile.Listener=events.TileListener;
    for (const method of ["getHeight","getIntHeight","getRawHeight","getWaterLevel","getTerrain",
        "setHeight","setRawHeight","setWaterLevel","setTerrain","getSlope","getFloodedCount"]) {
        const target = ["getSlope","getFloodedCount"].includes(method) ? method : method+"At";
        Tile.prototype[method] = function(x,y,...args) {
            if (method === "getSlope") checkArea(x,y,1);
            if (method === "getFloodedCount") checkArea(x,y,args[0]);
            const u=this.x*128+local(x), v=this.y*128+local(y);
            if (method.startsWith("set")) return tileWriters.get(this.d)(this,target,u,v,args[0]);
            return this.d[target](u,v,...args);
        };
    }
    for (const method of ["getLayerValue","getBitLayerValue","setLayerValue","getBitLayerCount","getDistanceToEdge"]) {
        const target = method.endsWith("Value") ? method+"At" : method;
        Tile.prototype[method] = function(layer,x,y,...args) {
            if (method === "getBitLayerCount" || method === "getDistanceToEdge") checkArea(x,y,args[0]);
            const u=this.x*128+local(x), v=this.y*128+local(y);
            if (method==="setLayerValue") return tileWriters.get(this.d)(this,target,u,v,args[0],layer);
            return this.d[target](layer,u,v,...args);
        };
    }
    for (const [prefix,key] of [["Raw","raw"],["","height"],["Int","integer"]]) {
        const range = "get"+prefix+"HeightRange";
        Tile.prototype[range] = function() { return this.invoke("tileRanges",this.x,this.y)[key]; };
        Tile.prototype["getLowest"+prefix+"Height"] = function() { return this[range]()[0]; };
        Tile.prototype["getHighest"+prefix+"Height"] = function() { return this[range]()[1]; };
    }
    function enumType(names, members = () => ({})) {
        const values = names.map((name,ordinal) => Object.freeze({
            name: () => name, ordinal: () => ordinal, toString: () => name,
            toJSON: () => name, equals(other) { return this === other; },
            ...members(name,ordinal)
        }));
        return Object.freeze({...Object.fromEntries(values.map(v => [v.name(),v])),
            get class() { return this; },
            values: () => values.slice(),
            valueOf(name) {
                const item = values.find(v => v.name() === String(name));
                if (!item) throw new Error("Unknown enum value " + name);
                return item;
            }
        });
    }
    const LayerDataSize = enumType(["BIT","NIBBLE","BYTE","BIT_PER_CHUNK","NONE"],(name,i) => ({
        maxValue:[1,15,255,1,-1][i],
        toString(value) {
            if (!arguments.length) return name;
            const n = Number(value)|0;
            if (name === "NONE") return "N/A";
            if (name === "BYTE") return Math.trunc(n*100/255)+"%";
            if (name === "NIBBLE") {
                let strength = n>0 ? Math.trunc((n-1)*100/14)+1 : 0;
                if (strength === 51 || strength === 101) strength--;
                return strength+"%";
            }
            return n === 0 ? "off" : "on";
        }
    }));
    const GameType = enumType(["SURVIVAL","CREATIVE","ADVENTURE","HARDCORE"]);
    const DimensionBorder=enumType(["VOID","WATER","LAVA","ENDLESS_VOID","ENDLESS_WATER","ENDLESS_LAVA","BARRIER","ENDLESS_BARRIER"],
        name=>({isEndless:()=>name.startsWith("ENDLESS_")}));
    const DimensionLayerAnchor=enumType(["BEDROCK","TERRAIN"]);
    // BARIER is the spelling used by Java's serialized Dimension.WallType.
    const WallType=enumType(["BEDROCK","BARIER"]);
    function terrainSet(ordinals) { return new HashSet(ordinals.map(i=>terrainValues[i])); }
    function dimensionEnums(target,read,write,includeAnchors) {
        const fields={border:DimensionBorder,wallType:WallType,roofType:WallType};
        if (includeAnchors) {
            fields.topLayerAnchor=DimensionLayerAnchor;
            fields.subsurfaceLayerAnchor=DimensionLayerAnchor;
        }
        for (const [key,type] of Object.entries(fields)) {
            const suffix=key[0].toUpperCase()+key.slice(1);
            target["get"+suffix]=()=>{
                const name=read(key);
                return name==null ? null : type.valueOf(name);
            };
            target["set"+suffix]=value=>{
                write(key,value==null && type!==DimensionLayerAnchor ? null : type.valueOf(value).name());
            };
        }
    }
    const Role = enumType(["DETAIL","MASTER","CAVE_FLOOR","FLOATING_FLOOR"]);
    class Anchor {
        constructor(dim,role,invert,id) {
            this.dim = Number(dim);
            this.role = Role.valueOf(role);
            this.invert = !!invert;
            this.id = Number(id);
        }
        static from(a) { return new Anchor(a.dim,a.role,a.invert,a.id); }
        getDefaultName() {
            let name = ["Surface","Nether","End"][this.dim] ?? ("Dimension "+this.dim);
            name += [""," Master"," Cave Floor"," Floating Floor"][this.role.ordinal()];
            return name + (this.invert ? " Ceiling" : "") + (this.id ? " "+this.id : "");
        }
        equals(a) { return a instanceof Anchor && a.dim === this.dim && a.role === this.role && a.invert === this.invert && a.id === this.id; }
        toString() { return this.dim+" "+this.role+(this.invert ? " CEILING" : "")+(this.id ? " "+this.id : ""); }
    }
    ["NORMAL","NETHER","END"].forEach((key,i) => {
        Anchor[key+"_DETAIL"] = Object.freeze(new Anchor(i,Role.DETAIL,false,0));
        Anchor[key+"_DETAIL_CEILING"] = Object.freeze(new Anchor(i,Role.DETAIL,true,0));
    });
    Anchor.NORMAL_MASTER = Object.freeze(new Anchor(0,Role.MASTER,false,0));
    class BorderSettings {
        constructor(settings={},update=null) {
            this.data = {centreX:0,centreY:0,size:60000000,safeZone:5,warningBlocks:5,warningTime:15,
                sizeLerpTarget:60000000,sizeLerpTime:0,damagePerBlock:Math.fround(0.2),...settings};
            this.update = update;
            this.changes = 0;
        }
        clone() { return new BorderSettings(this.data); }
        getChangeNo() { return this.changes; }
    }
    for (const key of Object.keys(new BorderSettings().data)) {
        const suffix = key[0].toUpperCase()+key.slice(1);
        BorderSettings.prototype["get"+suffix] = function() { return this.data[key]; };
        BorderSettings.prototype["set"+suffix] = function(n) {
            const v = key === "damagePerBlock" ? Math.fround(n) : Number(n);
            if (v !== this.data[key]) {
                this.update?.("border."+key,v);
                this.data[key] = v;
                this.changes++;
            }
        };
    }
    // Dimension exposes read-only views of its HashMap, not a snapshot.
    // toArray() takes a snapshot suitable for removing tiles during traversal.
    class TileView {
        constructor(api,invoke,wrap,type,version) {
            Object.assign(this,{api,invoke,wrap,type,version});
            Object.freeze(this);
        }
        size() { return this.api.getTileCount(); }
        isEmpty() { return this.size()===0; }
        contains(item) { return item instanceof this.type && this.api.isTilePresent(item.x,item.y); }
        containsAll(items) { return Array.from(items).every(item=>this.contains(item)); }
        iterator() {
            const coords=this.invoke("tileCoords"), version=this.version();
            let i=0;
            return {hasNext:()=>i<coords.length,next:()=>{
                if (version!==this.version()) throw new Error("ConcurrentModificationException");
                if (i>=coords.length) throw new Error("No such element");
                return this.wrap(...coords[i++]);
            }};
        }
        *[Symbol.iterator]() {
            const it=this.iterator();
            while (it.hasNext()) yield it.next();
        }
        toArray(out) {
            const items=Array.from(this);
            if (!out || out.length<items.length) return items;
            for (let i=0;i<items.length;i++) out[i]=items[i];
            if (out.length>items.length) out[items.length]=null;
            return out;
        }
        forEach(fn) { for (const item of this) fn(item); }
    }
    class TileVisitor {
        constructor(visitor) {
            this.visit=typeof visitor==="function" ? visitor : visitor.visit.bind(visitor);
        }
    }
    class TileVisitationBuilder {
        constructor(d,readOnly,snapshot) {
            this.dimension=d;
            this.readOnly=readOnly;
            this.snapshot=snapshot;
            this.selection=false;
        }
        forFilter(filter) { this.filter=filter; return this; }
        forBrush(brush,x,y) { this.brush=brush; this.x=x|0; this.y=y|0; return this; }
        forSelection() { this.selection=true; return this; }
        andDo(visitor,progress) {
            const d=this.dimension;
            const f=this.filter instanceof DefaultFilter ? this.filter : null;
            // Dimension.TileVisitationBuilder only checks the selection masks
            // for inSelection filters when forSelection() has not been called.
            const selected=!this.selection && f?.isInSelection();
            const only=f?.getOnlyOnLayer(), except=f?.getExceptOnLayer();
            let left=-2147483648,top=left,right=2147483647,bottom=right;
            if (this.brush!=null) {
                const r=this.brush.getBoundingBox();
                const x=(this.x+r.x)|0, y=(this.y+r.y)|0;
                left=x>>7; top=y>>7;
                right=(x+r.width-1)>>7; bottom=(y+r.height-1)>>7;
            }
            const {coords,get,total=d.getTileCount()}=this.snapshot(this.readOnly);
            const visit=typeof visitor==="function" ? visitor : t=>visitor.visit(t);
            let count=0;
            // Snapshot coordinates only. A callback may change the contents of
            // a later tile or add tiles that are outside this visitation.
            for (const [x,y] of coords) {
                const tile=get(x,y);
                if (!tile) throw new Error("Missing tile during visitation");
                if (x>=left && x<=right && y>=top && y<=bottom &&
                    (!selected || tile.containsOneOf(builtins.get("SelectionBlock"),builtins.get("SelectionChunk"))) &&
                    (!only || tile.hasLayer(only)) && (!except || !tile.hasLayer(except))) {
                    if (this.readOnly) visit(tile);
                    else {
                        tile.inhibitEvents();
                        try { visit(tile); } finally { tile.releaseEvents(); }
                    }
                }
                count++;
                progress?.setProgress(Math.fround(Math.fround(count)/Math.fround(total)));
            }
        }
    }
    const dimensionIds = new WeakMap();
    const dimensionMappings = new WeakMap();
    const combinedTargets = new WeakMap();
    function themeWrites(tile,x,y,result) {
        if (!result) return;
        if (typeof result==="number") {
            if (!tile.lease) for (let i=0;i<result;i++) tile.d.changed();
            return;
        }
        const terrain=terrainValues[result.terrain];
        if (!result.simple || tile.getTerrain(x,y)!==terrain) tile.setTerrain(x,y,terrain);
        for (const [info,value] of result.layers) {
            const layer=wrapLayer(info);
            if (layer.size==="BIT" || layer.size==="BIT_PER_CHUNK") {
                const set=result.simple ? value>0 && (value===15 || call("themeBit",value)) : !!value;
                if (!result.simple || tile.getBitLayerValue(layer,x,y)!==set)
                    tile.setBitLayerValue(layer,x,y,set);
            } else if (!result.simple || tile.getLayerValue(layer,x,y)!==value) {
                tile.setLayerValue(layer,x,y,value);
            }
        }
    }
    function applyCompiledTheme(tile,x,y,theme) {
        if (tile instanceof TileSnapshot) readOnlySnapshot();
        undo.edit(tile.d,tile.x,tile.y);
        const [world,anchor]=dimensionIds.get(tile.d);
        x=local(x); y=local(y);
        const result=call("applyCompiledTheme",world,anchor,theme.compiledId(world),
            tile.x*128+x,tile.y*128+y,!!events.observed(tile));
        themeWrites(tile,x,y,result);
    }
    function readOnlySnapshot() { throw new Error("UnsupportedOperationException"); }
    const snapshotStates=new WeakMap(), attachedAt=new WeakMap();
    class TileSnapshot extends Tile {
        plantSeed() { return readOnlySnapshot(); }
        removeSeed() { return readOnlySnapshot(); }
        toString() { return "TileSnapshot[x="+this.x+",y="+this.y+"]"; }
        getMinHeight() { return snapshotStates.get(this).min; }
        getMaxHeight() { return snapshotStates.get(this).max; }
        getClass() { return TileSnapshot; }
        unregister() {}
    }
    for (const name of ["addListener","register","setHeight","setRawHeight","setWaterLevel","setTerrain",
            "setBitLayerValue","setLayerValue","clearLayerData","setMinMaxHeight","inhibitEvents","releaseEvents"])
        TileSnapshot.prototype[name]=readOnlySnapshot;
    // TileUndoBufferKey compares the original tile by identity. Unregistering
    // removes its keys from every frame, but buffers already fetched by the
    // TileSnapshot remain readable. Track each buffer independently.
    const heightBuffer=1, terrainBuffer=2, waterBuffer=4, bitBuffer=8, layerBuffer=16;
    const snapshotReads={
        getHeight:heightBuffer,getRawHeight:heightBuffer,getIntHeight:heightBuffer,getSlope:heightBuffer,
        getRawHeightRange:heightBuffer,getHeightRange:heightBuffer,getIntHeightRange:heightBuffer,
        getTerrain:terrainBuffer,getAllTerrains:terrainBuffer,
        getWaterLevel:waterBuffer,getHighestWaterLevel:waterBuffer,
        getFloodedCount:heightBuffer|waterBuffer|bitBuffer,
        getBitLayerValue:bitBuffer,getBitLayerCount:bitBuffer,getDistanceToEdge:bitBuffer,
        getLayerValue:layerBuffer,getLayers:layerBuffer|bitBuffer,getLayersAt:layerBuffer|bitBuffer,
        hasLayer:0
    };
    for (const [method,bits] of Object.entries(snapshotReads)) {
        TileSnapshot.prototype[method]=function(...args) {
            const state=snapshotStates.get(this);
            let mask=bits;
            if (method==="hasLayer") mask=["BIT","BIT_PER_CHUNK"].includes(args[0].size) ? bitBuffer : layerBuffer;
            // WPCore's TileSnapshot.ensureReadable has no TALL_HEIGHTMAP or
            // TALL_WATERLEVEL cases. Those arrays keep their constructor zeros.
            if (state.max-state.min>256 && (mask & (heightBuffer|waterBuffer))) {
                if (method.endsWith("Range")) {
                    const level=method==="getRawHeightRange" ? 0 : state.min;
                    return [level,level];
                }
                if (method==="getHighestWaterLevel") return state.min;
                const [x,y,r]=args;
                local(x); local(y);
                if (method==="getSlope") { checkArea(x,y,1); return 0; }
                if (method==="getFloodedCount") {
                    checkArea(x,y,r);
                    state.read(bitBuffer);
                    return 0;
                }
                return method==="getRawHeight" ? 0 : state.min;
            }
            const target=state.read(mask);
            return Tile.prototype[method].apply(target,args);
        };
    }
    function bindSnapshotTiles(api,{source,invoke:live,original,revision,attached},invoke,cache,lease) {
        // DimensionSnapshot overrides getTile(Point), but inherits getTile(int,int)
        // and the cell getters from Dimension. Its own Dimension.tiles stays empty.
        let lastRevision=Infinity;
        let capture=()=>{
            live("captureSnapshotTiles",lease());
            lastRevision=revision();
            for (const snapshot of cache.values()) {
                const state=snapshotStates.get(snapshot);
                if (!state.registered()) state.detached=true;
            }
            capture=null;
        };
        const valid=undo.watchSnapshot(source,capture);
        const readers={};
        for (const method of ["getLayersAt","getHeightAt","getIntHeightAt","getRawHeightAt",
                "getWaterLevelAt","getTerrainAt","getSlope","getFloodedCount","getLayerValueAt",
                "getBitLayerValueAt","getBitLayerCount","getDistanceToEdge"]) readers[method]=api[method];
        const key=(x,y)=>x+","+y;
        function tile(x,y,limits) {
            const k=key(x,y);
            if (cache.has(k)) return cache.get(k);
            const parent=original(x,y);
            const [min,max]=limits ?? live("tileLimits",x,y);
            const frozen=Object.assign(Object.create(Tile.prototype),{d:readers,invoke,x,y});
            const snapshot=Object.assign(Object.create(TileSnapshot.prototype),{d:api,invoke,x,y});
            const state={
                min,max,readable:0,detached:false,
                registered:()=>parent.d===source && attached(parent)<=lastRevision && valid.registered(parent),
                read(mask) {
                    if (mask & ~this.readable) {
                        if (!valid.frame()) throw new Error("IllegalStateException: Undo history frame no longer available");
                        if (!this.registered()) throw new Error("NullPointerException: Missing tile undo buffer");
                        this.readable|=mask;
                    }
                    return capture || this.detached ? parent : frozen;
                }
            };
            snapshotStates.set(snapshot,state);
            cache.set(k,snapshot);
            return snapshot;
        }
        function lookup(x,y) {
            return cache.get(key(x,y)) ?? (source.isTilePresent(x,y) ? tile(x,y) : null);
        }
        function populate() {
            for (const [x,y,limits] of live("snapshotTiles")) tile(x,y,limits);
        }
        const cachedCoords=()=>Array.from(cache.values(),t=>[t.x,t.y]);
        const view=new TileView({
            getTileCount:()=>cache.size,
            isTilePresent:(x,y)=>cache.has(key(x,y))
        },()=>invoke("snapshotOrder",cachedCoords()),tile,Tile,()=>cache.size);
        api.getTile=(point,...rest)=>rest.length===0 ? lookup(...coordinates(point)) : null;
        api.getTileForEditing=()=>null;
        api.getTiles=()=>{ populate(); return view; };
        api.getTileCoords=()=>source.getTileCoords();
        const visit=readOnly=>({coords:live("visitOrder"),get:readOnly ? lookup : api.getTileForEditing});
        api.visitTiles=()=>new TileVisitationBuilder(api,true,visit);
        api.visitTilesForEditing=()=>new TileVisitationBuilder(api,false,visit);
        bindViewRanges(api);
        bindViewBiomes(api);
        // The six overridden accessors are captured at construction. getExtent
        // reads the empty superclass bounds, including Java integer overflow.
        const bounds=invoke("extent");
        for (const key of ["lowestX","highestX","lowestY","highestY","width","height"])
            api["get"+key[0].toUpperCase()+key.slice(1)]=()=>bounds[key];
        api.getExtent=()=>new heightMaps.Rectangle(2147483647,2147483647,2,2);
        api.getTileCount=api.getSlope=api.getFloodedCount=api.getBitLayerCount=api.getDistanceToEdge=()=>0;
        api.isTilePresent=api.getBitLayerValueAt=api.containsOneOf=()=>false;
        api.isBorderTile=()=>api.getBorder()?.isEndless() ?? false;
        api.getHeightAt=()=>-3.4028234663852886e38;
        api.getIntHeightAt=(x,y,missing=-2147483648)=>Number(missing)|0;
        api.getRawHeightAt=api.getWaterLevelAt=()=>-2147483648;
        api.getLayerValueAt=layer=>layer.getDefaultValue();
        api.getTerrainAt=api.getLayersAt=()=>null;
        api.getAllTerrains=api.getAllLayers=()=>new HashSet();
    }
    const snapshotBiome=__snapshotBiome;
    delete globalThis.__snapshotBiome;
    function autoBiomeForTile(dim,tile,u,v,fallback) {
        if (dim===1 || dim===2) return dim===1 ? 8 : 9;
        u=local(u);
        v=local(v);
        if (typeof tile.at==="function") tile=tile.at(u,v);
        if (!(tile instanceof TileSnapshot)) {
            return tile.invoke("tileAutoBiome",tile.x,tile.y,[u,v,fallback|0,dim]);
        }
        return snapshotBiome(field=>{
            switch (field) {
                case "height": return tile.getIntHeight(u,v);
                case "water": return tile.getWaterLevel(u,v);
                case "waterTerrain": return Number(tile.getTerrain(u,v)===Terrain.WATER);
                case "terrainBiome": {
                    const terrain=tile.getTerrain(u,v);
                    return terrain.isConfigured() ? terrain.getDefaultBiome() : -1;
                }
                default: {
                    const layer=builtins.get(field);
                    return layer.size==="BIT" ? Number(tile.getBitLayerValue(layer,u,v))
                        : tile.getLayerValue(layer,u,v);
                }
            }
        },fallback|0);
    }
    function bindViewBiomes(api) {
        api.getAutoBiome=(x,y,missing=-1,defaultBiome=-1)=>{
            const dim=api.getAnchor().dim;
            if (dim===1 || dim===2) return dim===1 ? 8 : 9;
            if (x instanceof Tile) return autoBiomeForTile(dim,x,y,missing,defaultBiome);
            const tile=api.getTile(x>>7,y>>7);
            return tile ? autoBiomeForTile(dim,tile,x&127,y&127,missing) : missing|0;
        };
        api.getMostPrevalentBiome=(x,y,missing)=>{
            let tile=api.getTile(x>>5,y>>5);
            if (!tile) return missing|0;
            // Biome cells align to 4 blocks and always have a single chunk owner.
            const u=x&31,v=y&31;
            if (typeof tile.at==="function") tile=tile.at(u<<2,v<<2);
            return tile.invoke("tilePrevalentBiome",tile.x,tile.y,[u,v,missing|0,api.getAnchor().dim]);
        };
    }
    function bindViewRanges(api) {
        // Range queries use the virtual getTiles(), including previously cached
        // tiles that have since disappeared from the source dimension.
        function heights(which,kind) {
            const min=api.getMinHeight(), ceiling=(api.getMaxHeight()-1-min)*256;
            let low=2147483647, high=-2147483648;
            for (const t of api.getTiles()) {
                const [lo,hi]=t.getRawHeightRange();
                low=Math.min(low,lo);
                high=Math.max(high,hi);
                if ((which===1 || low<=0) && (which===0 || high>=ceiling)) break;
            }
            const convert=n=>{
                if (kind==="Raw") return n;
                const h=Math.fround(Math.fround(n)/256+min);
                return kind==="Int" ? Math.round(h) : h;
            };
            return which===0 ? convert(low) : which===1 ? convert(high) : [convert(low),convert(high)];
        }
        for (const prefix of ["Raw","","Int"]) {
            api["get"+prefix+"HeightRange"]=()=>heights(2,prefix);
            api["getLowest"+prefix+"Height"]=()=>heights(0,prefix);
            api["getHighest"+prefix+"Height"]=()=>heights(1,prefix);
        }
    }
    function dimension(world, id, loose=null, resources=null, snapshotView=false) {
        let uuid;
        const route=[world,loose==null ? id : {...id,loose}];
        // Observed bulk edits must pass through the dimension setters in scan
        // order. Otherwise Rust reports the writes completed before any error.
        function observeWrites() {
            return !!dirtyTiles || undo.tracked(api) || combinedTargets.get(api).observed();
        }
        function countWrites(result) {
            callbacks.count(result.changes);
            if (result.failure) throw new Error(result.failure);
        }
        const finish = (dir,x,y,sediment) => {
            const observed=observeWrites();
            const result=invoke("finish",String(dir),[x|0,y|0],observed,sediment|0);
            if (!observed) return countWrites(result);
            const profiles=new Map();
            try {
                for (;;) {
                    const pixel=call("finishNext",result);
                    if (!pixel) break;
                    const [wx,wy,t,code]=pixel;
                    if (t!=null) api.setTerrainAt(wx,wy,terrainValues[t]);
                    if (code===0) continue;
                    if (code<0 || code>255) throw new Error("invalid bed code");
                    if (!profiles.has(code))
                        profiles.set(code,wrapLayer(invoke("finishProfile",code,sediment|0)));
                    api.setBitLayerValueAt(profiles.get(code),wx,wy,true);
                }
            } finally { call("finishClose",result); }
        };
        const lease=snapshotView ? __lease(loose,8) : null;
        const invoke = (method, ...args) => {
            if (lease) lease();
            return call("dimension", world, route[1], method, ...args);
        };
        if (!invoke("exists")) return null;
        let dirtyTiles=null;
        function inhibit(tile) {
            if (dirtyTiles && tile && !tile.isEventsInhibited()) {
                tile.inhibitEvents();
                dirtyTiles.add(tile);
            }
            return tile;
        }
        const tiles=new Map();
        function writeCell(source,method,x,y,value,layer) {
            // Tile.set* is a direct write. Dimension.set* first obtains a
            // tile for editing, which may defer its listener callbacks.
            if (!source && dirtyTiles) source=api.getTileForEditing(x>>7,y>>7);
            const buffer=layer ? (method==="setBitLayerValueAt" ? 8 : 16) :
                method==="setWaterLevelAt" ? 4 : method==="setTerrainAt" ? 2 : 1;
            undo.edit(api,x>>7,y>>7,buffer,!source);
            let changed,kind;
            if (layer) {
                kind="layerDataChanged";
                changed=invoke(method,layer.index,x,y,method==="setBitLayerValueAt" ? !!value : Number(value));
            } else if (method==="setWaterLevelAt") {
                kind="waterLevelChanged";
                changed=setWater(x,y,Number(value));
            } else {
                const terrain=method==="setTerrainAt";
                kind=terrain ? "terrainChanged" : "heightMapChanged";
                changed=invoke(method,x,y,terrain ? value.ordinal() : Number(value));
            }
            if (!changed) return;
            // A tile without a JS wrapper has just the owning dimension as
            // listener. Do not allocate a Tile for every raster write.
            if (!source && tiles.size) source=tiles.get((x>>7)+","+(y>>7));
            if (source) events.notify(source,kind,layer);
            else api.changed();
        }
        const settingsCache=new Map();
        const saveSettings=settings=>invoke("setLayerSettings",settings.layerName,settings.data);
        function bindSettings(name,settings) {
            settingsCache.get(name)?.owners.delete(saveSettings);
            settingsCache.set(name,settings);
            settings?.owners.add(saveSettings);
            return settings;
        }
        const writeWater = id.detached==null && __waterWriter(world,JSON.stringify(id));
        const setWater = (x,y,z)=>writeWater && route[1].loose==null
            ? writeWater(x,y,z) : invoke("setWaterLevelAt",x,y,z);
        Object.freeze(id);
        const api = {
            finish,
            applyOceanMask(map,x,y,level) {
                // Observers, undo buffers and detached tiles require the normal callbacks.
                if (observeWrites() || id.detached!=null || route[1].loose!=null) return false;
                const bitmap=map.getImage().snapshot();
                const count=invoke("applyOceanMask",bitmap.handle(),[x|0,y|0],Number(level));
                if (count==null) return false;
                callbacks.count(count);
                return true;
            },
            setWaterLevelAt(x,y,z) {
                if (typeof x==="object") writeCell(null,"setWaterLevelAt",Number(x.x),Number(x.y),y);
                else writeCell(null,"setWaterLevelAt",Number(x),Number(y),z);
            },
            getMinHeight: () => invoke("getMinHeight"),
            getMaxHeight: () => invoke("getMaxHeight"),
            setMinHeight: n => invoke("setProperty","minHeight",n|0),
            setMaxHeight: n => invoke("setProperty","maxHeight",n|0),
            getAnchor: () => id,
            getId: ()=>uuid ??= types.get("java.util.UUID").fromString(invoke("getId")),
            getName: () => invoke("getName") ?? id.getDefaultName(),
            setName: name => invoke("setProperty","name",String(name)),
            getScale: () => invoke("getScale"),
            setScale: n => invoke("setProperty","scale",Number(n)),
            isBottomless: () => invoke("isBottomless"),
            setBottomless: enabled => invoke("setProperty","bottomless",!!enabled),
            setCeilingHeight: n => invoke("setProperty","ceilingHeight",Number(n)),
            getWorld: () => worldObjects.get(world),
            getLayersAt(x,y) {
                const entries = invoke("getLayersAt",...coordinates(x,y));
                return entries && new HashMap(entries.map(e => [wrapLayer(e),e.value]));
            },
            getCustomLayers(expand=false) {
                syncCombined(world);
                return new ArrayList(invoke("getCustomLayers",!!expand).map(wrapLayer));
            },
            setCustomLayers(layers) {
                const ids=Array.from(layers,layer=>layer.index);
                invoke("setCustomLayers",ids);
                syncCombined(world);
            },
            getAllLayers(expand) {
                syncCombined(world);
                return new HashSet(invoke("getAllLayers",!!expand).map(wrapLayer));
            },
            getLayerSettings(layer) {
                const name=layer.getName(), entry=settingTypes.get(name);
                if (!entry || entry.layer!==layer) return null;
                if (settingsCache.has(name)) return settingsCache.get(name);
                const data=invoke("getLayerSettings",name);
                return bindSettings(name,data ? Object.assign(Object.create(entry.type.prototype),{data,layerName:name,owners:new Set()}) : null);
            },
            setLayerSettings(layer,settings) {
                const name=layer.getName();
                if (settings!=null && (!(settings instanceof ExporterSettings) || settings.getLayer()!==layer))
                    throw new Error("Settings do not match "+name);
                if (settingTypes.get(name)?.layer!==layer) return;
                if (beans.equal(api.getLayerSettings(layer),settings)) return;
                invoke("setLayerSettings",name,settings?.data ?? null);
                bindSettings(name,settings ?? null);
                api.changed();
            },
            getAllLayerSettings() {
                const map=new HashMap();
                for (const {layer} of settingTypes.values()) {
                    const settings=api.getLayerSettings(layer);
                    if (settings) map.set(layer,settings);
                }
                return fixedMap(...Array.from(map).flat());
            },
            getMinimumLayers() {
                return new HashSet(Array.from(api.getAllLayerSettings().values())
                    .filter(settings=>settings.isApplyEverywhere()).map(settings=>settings.getLayer()));
            },
            getExportSettings() {
                const settings = invoke("getExportSettings");
                return settings && new JavaExportSettings(...settings.modes, ...settings.flags);
            },
            setExportSettings: settings => invoke("setExportSettings", settings),
            forestFloor(dir,x,y) {
                const observed=observeWrites();
                const result=invoke("forestFloor",String(dir),[x|0,y|0],observed);
                if (!observed) return countWrites(result);
                try {
                    const soils=result.soils.map(wrapLayer), details=wrapLayer(result.details);
                    const flora=result.flora.map(wrapLayer);
                    for (;;) {
                        const pixel=invoke("forestNext",result.index);
                        if (!pixel) break;
                        const [wx,wy,g,r,p]=pixel;
                        if (g>soils.length) throw new Error("invalid forest soil");
                        if (g>0) api.setBitLayerValueAt(soils[g-1],wx,wy,true);
                        if (r>15) throw new Error("invalid forest detail intensity");
                        if (r>0) api.setLayerValueAt(details,wx,wy,r);
                        if (p>flora.length) throw new Error("invalid forest flora");
                        if (p>0) api.setBitLayerValueAt(flora[p-1],wx,wy,true);
                    }
                } finally { call("forestClose",result.index); }
            },
            getCeilingHeight: () => invoke("getCeilingHeight"),
            getIntHeightAt: (x,y,missing=-2147483648) => invoke("getIntHeightAt",...coordinates(x,y),Number(missing)),
            getAutoBiome(x,y,missing=-1,defaultBiome=-1) {
                if (x instanceof Tile) return autoBiomeForTile(id.dim,x,y,missing,defaultBiome);
                return invoke("getAutoBiome",...coordinates(x,y),Number(missing));
            },
            getMostPrevalentBiome: (x,y,missing)=>invoke("getMostPrevalentBiome",Number(x),Number(y),Number(missing)),
            getDistancesToEdge: (layer,r)=>heightMaps.tileCache(invoke("getDistancesToEdge",layer.index,Math.fround(r))),
            getEdgeHeights(layer,r) {
                syncCombined(world,layer.index);
                return heightMaps.tileCache(invoke("getEdgeHeights",layer.index,Math.fround(r)));
            },
            getTopLayerDepth: (x,y,z)=>invoke("getTopLayerDepth",Number(x),Number(y),Number(z)),
            getAllTerrains: ()=>terrainSet(invoke("getAllTerrains")),
            getTileFactory: () => themes.factory(api,invoke),
            applyTheme(x,y) {
                const factory=themes.factories.get(api);
                const [u,v]=coordinates(x,y);
                if (!factory?.theme) {
                    undo.edit(api,u>>7,v>>7,0,true);
                    const tile=dirtyTiles ? api.getTileForEditing(u>>7,v>>7) : tiles.get((u>>7)+","+(v>>7));
                    const live=!!tile && !!events.observed(tile);
                    const result=invoke("applyTheme",u,v,live);
                    if (live) themeWrites(tile,u&127,v&127,result);
                    else if (result) callbacks.count(result);
                    return;
                }
                const target=api.getTileForEditing(u>>7,v>>7);
                if (target) factory.applyTheme(target,u&127,v&127);
            },
            getExtent() {
                const r=invoke("extent");
                return new heightMaps.Rectangle(r.lowestX,r.lowestY,r.width,r.height);
            },
            getSubsurfaceMaterial: ()=>terrainValues[invoke("getProperty","subsurfaceMaterial")],
            setSubsurfaceMaterial: terrain=>invoke("setProperty","subsurfaceMaterial",terrain.name()),
            getUndergroundBiome: ()=>invoke("getProperty","undergroundBiome"),
            setUndergroundBiome: id=>invoke("setProperty","undergroundBiome",id==null ? null : Number(id)|0),
            getLastViewPosition() {
                const [x,y]=invoke("getProperty","lastViewPosition");
                return new Point(x,y);
            },
            setLastViewPosition: point=>invoke("setProperty","lastViewPosition",coordinates(point)),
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
            isEventsInhibited: ()=>dirtyTiles!==null,
            setEventsInhibited(value) {
                if (!!value===(dirtyTiles!==null)) throw new Error("eventsInhibited already "+value);
                if (value) {
                    dirtyTiles=new Set();
                    callbacks.begin();
                }
                else {
                    const changed=dirtyTiles;
                    dirtyTiles=null;
                    callbacks.end();
                    for (const tile of changed) tile.releaseEvents();
                }
            },
            clearLayerData(layer,y,excluded) {
                if (arguments.length>1) {
                    const tile=api.getTileForEditing(layer>>7,y>>7);
                    if (tile) tile.clearLayerData(layer&127,y&127,excluded);
                    return;
                }
                if (dirtyTiles || tiles.size) {
                    for (const t of api.getTiles()) if (t.hasLayer(layer)) inhibit(t).clearLayerData(layer);
                } else {
                    undo.edit(api);
                    callbacks.count(layer===populate ? invoke("clearPopulate") : invoke("clearLayer",layer.index));
                }
            }
        };
        const read=key=>invoke("getProperty",key);
        const write=(key,value)=>invoke("setProperty",key,value);
        dimensionEnums(api,read,write,true);
        for (const key of ["topLayerMinDepth","topLayerVariation","borderSize","borderLevel","gridSize",
                "contourSeparation","gridEnabled","contoursEnabled","overlaysEnabled","coverSteepTerrain"]) {
            const suffix=key[0].toUpperCase()+key.slice(1);
            const flag=key.endsWith("Enabled") || key==="coverSteepTerrain";
            api[(flag?"is":"get")+suffix]=()=>read(key);
            api["set"+suffix]=v=>write(key,flag ? Boolean(v) : Number(v)|0);
        }
        for (const method of ["getHeightAt","getRawHeightAt","getWaterLevelAt","getSlope","isTilePresent","isBorderTile"]) {
            api[method] = (x,y) => invoke(method,...coordinates(x,y));
        }
        for (const method of ["setHeightAt","setRawHeightAt","setTerrainAt"]) {
            api[method] = (x,y,v) => {
                const value = typeof x === "object" ? y : v;
                writeCell(null,method,...coordinates(x,y),value);
            };
        }
        for (const method of ["getLayerValueAt","setLayerValueAt","getBitLayerValueAt","setBitLayerValueAt","getBitLayerCount","getDistanceToEdge"]) {
            api[method] = (layer,x,y,v) => {
                const value = typeof x === "object" ? y : v;
                if (method.startsWith("set")) writeCell(null,method,...coordinates(x,y),value,layer);
                else return invoke(method,layer.index,...coordinates(x,y),Number(value));
            };
        }
        for (const key of ["lowestX","highestX","lowestY","highestY","width","height"]) {
            api["get"+key[0].toUpperCase()+key.slice(1)] = () => invoke("extent")[key];
        }
        for (const [prefix,key] of [["Raw","raw"],["","height"],["Int","integer"]]) {
            api["get"+prefix+"HeightRange"] = () => invoke("ranges")[key];
            api["getLowest"+prefix+"Height"] = () => invoke("ranges")[key][0];
            api["getHighest"+prefix+"Height"] = () => invoke("ranges")[key][1];
        }
        Object.setPrototypeOf(api,Dimension.prototype);
        dimensionIds.set(api,route);
        tileWriters.set(api,writeCell);
        if (id.detached!=null) return api;
        if (resources) {
            invoke("setLayerSettings","Resources",resources.data);
            bindSettings("Resources",resources);
        }
        const callbacks=events.bindDimension(api);
        undo.bind(api,invoke,callbacks);
        attributes.bind(api,(key,edit)=>{
            if (edit?.managed && edit.remove!==undefined) undo.edit(api);
            return invoke("attribute",key,edit);
        },api.changed);
        let revision=0, transformedAt=0;
        combinedTargets.set(api,{
            observed() {
                for (const tile of tiles.values()) if (events.observed(tile)) return true;
                return false;
            },
            count:callbacks.count
        });
        dimensionMappings.set(api,(req,layer,filter,map)=>{
            const kind=layer ? "layerDataChanged" : "terrainChanged";
            function notify(x,y,changed) {
                const target=dirtyTiles ? inhibit(tile(x,y)) : tiles.get(x+","+y);
                if (!changed) return;
                if (target) events.notify(target,kind,layer);
                else api.changed();
            }
            let mode=dirtyTiles ? "deferred" : "count";
            if (!dirtyTiles) for (const t of tiles.values()) {
                if (t.isEventsInhibited()) mode="deferred";
                else if (events.observed(t)) { mode="live"; break; }
            }
            const scripted=map!=null && !heightMaps.nativeTree(map);
            // MappingOp fixes the intersection before the first sample. A
            // filter or tile listener may still edit the image or replace a
            // child map before the next sample, including on a skipped write.
            function bindReader() {
                const r=map.getExtent()==null ? null : map.getExtent();
                req.extent=r && [r.x|0,r.y|0,r.width|0,r.height|0];
                req.scripted=true;
                return (x,y,colour,scaled)=>{
                    if (colour) return map.getColour(x,y)>>>0;
                    return Number(map[scaled ? "getHeight(float,float)" : "getHeight(int,int)"](x,y));
                };
            }
            let sampler=scripted ? bindReader() : null;
            if (filter instanceof DefaultFilter) filter.setDimension(api);
            const specs=scripted ? null : filter?.specs?.();
            if (map && !sampler) {
                if (mode==="live" || (filter && specs==null)) sampler=bindReader();
                else req.image=map.nativeId();
            }
            if (sampler || (filter && specs==null)) {
                const mask=layer ? (layer.size==="BIT" || layer.size==="BIT_PER_CHUNK" ? 8 : 16) : 2;
                const handle=call("mapping",req,"live");
                runFilterMapping(handle,(x,y)=>{
                    const strength=filter ? Math.fround(filter.modifyStrength(x,y,1)) : 1;
                    if (strength!==0) undo.edit(api,x>>7,y>>7,mask,true);
                    return strength;
                },notify,sampler);
                return null;
            }
            req.filters=specs ?? [];
            undo.edit(api);
            if (mode!=="live") {
                const {changes,failure}=call("mapping",req,mode);
                if (mode==="count") callbacks.count(changes);
                else for (const [x,y,n] of changes) {
                    const target=dirtyTiles ? inhibit(tile(x,y)) : tiles.get(x+","+y);
                    if (target?.isEventsInhibited()) {
                        if (n) events.notify(target,kind,layer);
                    } else callbacks.count(n);
                }
                if (failure) throw new Error(failure);
                return null;
            }
            const handle=call("mapping",req,mode);
            try {
                for (;;) {
                    const result=call("mappingNext",handle);
                    if (!result) break;
                    notify(...result);
                }
            } finally { call("mappingClose",handle); }
            return null;
        });
        api.getTileCount=()=>invoke("tileCount");
        api.containsOneOf=(...layers)=>invoke("containsOneOf",layers.flat().map(l=>l.index));
        api.transform = (t,progress) => {
            progress?.setMessage("transforming "+api.getName()+"...");
            const factory=api.getTileFactory();
            const base=factory?.getHeightMap();
            const mapped=base && t.transform(base);
            let scaling=null;
            if (t.isScaling()) {
                if (!base) throw new Error("Scaling requires a tile factory");
                const theme=factory.getTheme();
                mapped.setSeed(factory.getSeed());
                theme.setSeed(factory.getSeed());
                scaling=[t.getScale(),factory.getMinHeight(),factory.getMaxHeight(),theme.getWaterHeight(),
                    factory.isFloodWithLava(),base.nativeId(),mapped.nativeId(),theme.compiledId(world)];
            }
            const observed=callbacks.listening();
            const removed=observed ? new HashSet(api.getTiles()) : null;
            const retained=Array.from(tiles.values(),tile=>[tile.x,tile.y]);
            garden.flush(world);
            const [originals,staged,count]=invoke("transformTiles",[t.turns,t.dx,t.dy],retained,scaling,observed);
            garden.refresh(world);
            api.clearUndo();
            for (const [slot,x,y] of originals) detach(tiles.get(x+","+y),world,slot);
            tiles.clear();
            transformedAt=++revision;
            api.changed();
            dirtyTiles=new Set();
            callbacks.begin();
            try {
                if (observed) {
                    // Lease every staged tile before running any user callbacks.
                    // A thrown exception must not strand native tile handles.
                    const incoming=staged.map(([slot,x,y])=>detach(Object.assign(Object.create(Tile.prototype),{x,y}),world,slot));
                    removed.locked=true;
                    callbacks.many("tilesRemoved",removed);
                    for (const replacement of incoming) api.addTile(replacement);
                } else callbacks.count(count);
                if (mapped) factory.setHeightMap(mapped);
                beans.overlays.get(api).transform(t);
                progress?.setProgress(1);
            } finally {
                dirtyTiles=null;
                callbacks.transformed();
            }
        };
        api.addTile = t => {
            if (!(t instanceof Tile)) throw new TypeError("Expected a Tile");
            const [owner]=dimensionIds.get(t.d);
            if (!t.lease) {
                if (api.isTilePresent(t.x,t.y)) throw new Error("Tile already set");
                throw new Error("Tile belongs to another dimension");
            }
            if (owner!==world) garden.flush(owner);
            invoke("addTile",t.x,t.y,t.lease(),owner);
            attachedAt.set(t,++revision);
            undo.detach(t);
            undo.add(api);
            delete t.lease;
            Object.assign(t,{d:api,invoke});
            tiles.set(t.x+","+t.y,t);
            events.attach(t,api);
            callbacks.single("tilesAdded",t);
            api.changed();
        };
        function removeTile(x,y) {
            const [tx,ty]=coordinates(x,y), key=tx+","+ty;
            const t=tiles.get(key) ?? ((dirtyTiles || callbacks.listening()) ? api.getTile(tx,ty) : null);
            const slot=invoke("removeTile",tx,ty,!!t);
            if (!t) undo.remove(api,tx,ty);
            revision++;
            tiles.delete(key);
            if (t) {
                detach(t,world,slot);
                callbacks.single("tilesRemoved",t);
            }
        }
        api.removeTile=(x,y)=>{ removeTile(x,y); api.changed(); };
        if (platformBindings.bundled) {
            // The patched Dimension.removeTileForEviction(Point) returns
            // immediately. The exported world remains usable by scripts.
            api.removeTileForEviction=point=>{};
        } else {
            api.removeTiles=coords=>{
                for (const point of coords) removeTile(point);
                api.changed();
            };
        }
        function tile(x,y) {
            const key = x+","+y;
            if (!tiles.has(key)) tiles.set(key,Object.assign(Object.create(snapshotView ? TileSnapshot.prototype : Tile.prototype),{d:api,invoke,x,y}));
            return tiles.get(key);
        }
        api.getTile = (x,y) => {
            const [tx,ty] = coordinates(x,y);
            return api.isTilePresent(tx,ty) ? tile(tx,ty) : null;
        };
        api.getTileForEditing = (x,y) => inhibit(api.getTile(x,y));
        function snapshot(readOnly) {
            const version=revision;
            const coords=invoke("visitOrder");
            // Avoid a host call per coordinate until a callback changes the tile set.
            function get(x,y) {
                const current=version===revision ? tile(x,y) : api.getTile(x,y);
                return readOnly ? current : inhibit(current);
            }
            return {coords,get};
        }
        api.visitTiles = () => new TileVisitationBuilder(api,true,snapshot);
        api.visitTilesForEditing = () => new TileVisitationBuilder(api,false,snapshot);
        bindBiomes(api,invoke);
        generators.bind(api,invoke);
        beans.bindOverlays(api,invoke,callbacks);
        api.getHiddenPalettes=()=>{
            const names=read("hiddenPalettes");
            return names==null ? null : new HashSet(names);
        };
        api.setHiddenPalettes=names=>write("hiddenPalettes",names==null ? null : Array.from(names,String));
        api.getSoloedPalette=()=>read("soloedPalette");
        api.setSoloedPalette=name=>write("soloedPalette",name==null ? null : String(name));
        api.isFixOverlayCoords=()=>read("fixOverlayCoords");
        api.setFixOverlayCoords=value=>write("fixOverlayCoords",!!value);
        if (!snapshotView) beans.watch(api,["name","subsurfaceMaterial","populate","border","borderLevel","borderSize",
            "minecraftSeed","gridEnabled","gridSize","overlaysEnabled","minHeight","maxHeight",
            "contourSeparation","contoursEnabled","topLayerMinDepth","topLayerVariation","bottomless",
            "lastViewPosition","customBiomes","coverSteepTerrain","undergroundBiome","ceilingHeight",
            "subsurfaceLayerAnchor","topLayerAnchor","exportSettings","generator","wallType","roofType",
            "scale","hiddenPalettes","soloedPalette"],api.changed);
        api.getTiles = () => new TileView(api,invoke,tile,Tile,()=>revision);
        api.getTileCoords = () => new TileView(api,invoke,(x,y)=>new Point(x,y),Point,()=>revision);
        api.getSnapshot=()=>{
            if (!api.isUndoAvailable()) throw new Error("IllegalStateException: No undo manager installed");
            attributes.flush(api);
            return dimension(world,id,invoke("dimensionSnapshot"),null,{
                source:api,invoke,original:tile,revision:()=>revision,
                attached:t=>attachedAt.get(t) ?? transformedAt
            });
        };
        if (snapshotView) {
            Object.setPrototypeOf(api,DimensionSnapshot.prototype);
            for (const name of Object.keys(api)) {
                if (/^(set|add|remove|clear|apply)/.test(name) && typeof api[name]==="function")
                    api[name]=readOnlySnapshot;
            }
            for (const name of ["changed","transform","finish","getLayerSettings","getAllLayerSettings"])
                api[name]=readOnlySnapshot;
            for (const name of ["registerUndoManager","unregisterUndoManager","addDimensionListener",
                    "addPropertyChangeListener","armSavePoint","clearUndo","clearRedo"])
                api[name]=()=>{};
            dimensionMappings.set(api,readOnlySnapshot);
            tileWriters.set(api,readOnlySnapshot);
            bindSnapshotTiles(api,snapshotView,invoke,tiles,lease);
        }
        return api;
    }
    const worlds = new WeakMap();
    const worldObjects = new Map();
    const mcemExports = new WeakSet();
    function compareStrings(left,right) {
        for (let i=0;i<Math.min(left.length,right.length);i++) {
            const delta=left.charCodeAt(i)-right.charCodeAt(i);
            if (delta) return delta;
        }
        return left.length-right.length;
    }
    function javaStringHash(text) {
        let hash=0;
        for (let i=0;i<text.length;i++) hash=(Math.imul(31,hash)+text.charCodeAt(i))|0;
        return hash;
    }
    class Layer {
        getClass() { return this.constructor; }
        getName() { return this.name; }
        getId() { return this.id ?? this.name; }
        getDescription() { return this.description ?? null; }
        getPriority() { return this.priority; }
        getMnemonic() { return this.mnemonic ?? "\0"; }
        getDefaultValue() { return this.default ?? 0; }
        getDataSize() { return LayerDataSize.valueOf(this.size); }
        isExportableToFile() { return this.exportable ?? true; }
        toString() { return this.name; }
        equals(other) { return other instanceof Layer && other.getId()===this.getId(); }
        hashCode() { return javaStringHash(this.getId()); }
        compareTo(other) {
            const a=this.getExportIndex?.(), b=other.getExportIndex?.();
            if (a!=null || b!=null) return a==null ? 1 : b==null ? -1 : Math.sign(a-b);
            if (this.priority!==other.priority) return Math.sign(this.priority-other.priority);
            if (this instanceof GroundCoverLayer && other instanceof GroundCoverLayer) {
                const delta=(Math.abs(other.getThickness())-Math.abs(this.getThickness()))|0;
                if (delta) return delta;
            }
            const left=this.getPalette?.(), right=other.getPalette?.();
            if (left!=null && right==null) return -1;
            if (left==null && right!=null) return 1;
            if (left!=null && left!==right) return compareStrings(left,right);
            return compareStrings(this.name,other.name);
        }
    }
    Layer.DataSize=LayerDataSize;
    class TreeLayer extends Layer {}
    // Java collections compare layers by ID and points by coordinates.
    // Prefix string keys as well so literal strings cannot alias objects.
    class MinecraftCoords {
        constructor(x,z) { this.x=x|0; this.z=z|0; Object.freeze(this); }
        getX() { return this.x; }
        getZ() { return this.z; }
        equals(other) { return other instanceof MinecraftCoords && other.x===this.x && other.z===this.z; }
        hashCode() { return Math.imul(this.x,65537)+this.z|0; }
        toString() { return this.x+","+this.z; }
    }
    let uuidClass;
    function equalityKey(value) {
        if (value?.[seedId]!=null) return "seed:"+value[seedId];
        if (value instanceof MinecraftCoords) return "chunk:"+value;
        if (value instanceof Path) return "path:"+pathKey(value.path);
        if (value instanceof File) return "file:"+pathKey(value.path);
        if (value instanceof Tile) return "tile:"+value.x+","+value.y;
        if (value instanceof Point) return "point:"+value.x+","+value.y;
        if (value instanceof Layer) return "layer:"+value.getId();
        if (value instanceof AttributeKey) return "attribute:"+value.key;
        if (value instanceof MixedMaterial) return "mixed:"+value.getId();
        if (uuidClass && value instanceof uuidClass) return "uuid:"+value;
        if (typeof value==="string") return "string:"+value;
        return value;
    }
    class HashSet {
        constructor(items) {
            this.members = new Map();
            this.locked = false;
            if (items != null && typeof items !== "number") this.addAll(items);
        }
        key(value) { return equalityKey(value); }
        writable() { if (this.locked) throw new Error("UnsupportedOperationException"); }
        contains(value) { return this.members.has(this.key(value)); }
        containsAll(values) { return Array.from(values).every(v => this.contains(v)); }
        add(value) {
            this.writable();
            const key = this.key(value);
            if (this.members.has(key)) return false;
            this.members.set(key,value);
            return true;
        }
        addAll(values) {
            this.writable();
            const before = this.size();
            for (const v of values) this.add(v);
            return this.size() !== before;
        }
        remove(value) { this.writable(); return this.members.delete(this.key(value)); }
        removeAll(values) {
            this.writable();
            const before = this.size();
            for (const v of values) this.remove(v);
            return this.size() !== before;
        }
        clear() { this.writable(); this.members.clear(); }
        forEach(action) { for (const value of this) action(value); }
        size() { return this.members.size; }
        isEmpty() { return this.size() === 0; }
        [Symbol.iterator]() { return this.members.values(); }
        toArray() { return Array.from(this); }
        iterator() {
            const source = this[Symbol.iterator]();
            let next = source.next(), last;
            return {
                hasNext: () => !next.done,
                next: () => {
                    if (next.done) throw new Error("No such element");
                    last = next;
                    next = source.next();
                    return last.value;
                },
                remove: () => {
                    if (!last) throw new Error("No current element");
                    this.remove(last.value);
                    last = null;
                }
            };
        }
    }
    class LinkedHashSet extends HashSet {}
    function fixedSet(...items) {
        const result = new LinkedHashSet(items);
        if (result.size() !== items.length) throw new Error("Duplicate set element");
        result.locked = true;
        return result;
    }
    const ExportStep = enumType(["CAVES","RESOURCES","LIGHTING","LEAVES"]);
    const EnumSet = {
        of: (...items) => new LinkedHashSet(items),
        copyOf: values => new LinkedHashSet(values),
        allOf: type => new LinkedHashSet(type.values()),
        noneOf: () => new LinkedHashSet()
    };
    class WorldExportSettings {
        constructor(dimensions=null,tiles=null,steps=null) {
            this.dimensions = dimensions;
            this.tiles = tiles;
            this.steps = steps;
        }
        getDimensionsToExport() { return this.dimensions; }
        getTilesToExport() { return this.tiles; }
        getStepsToSkip() { return this.steps; }
        setDimensionsToExport(values) { this.dimensions = values; }
        setTilesToExport(values) { this.tiles = values; }
        setStepsToSkip(values) { this.steps = values; }
        isExportEverything() {
            return [this.dimensions,this.tiles,this.steps].every(set => set == null || set[Symbol.iterator]().next().done);
        }
        toJSON() {
            const pack = (values,fn) => values == null ? null : Array.from(values,fn);
            return {dimensions:pack(this.dimensions,Number),tiles:pack(this.tiles,p => coordinates(p)),
                steps:pack(this.steps,String),immutable:this === WorldExportSettings.EXPORT_EVERYTHING,
                hashTiles:this.tiles instanceof HashSet && !(this.tiles instanceof LinkedHashSet)};
        }
        static from(data) {
            if (!data) return null;
            if (data.immutable) return this.EXPORT_EVERYTHING;
            const set = (values,fn) => values == null ? null : new LinkedHashSet(values.map(fn));
            return new WorldExportSettings(set(data.dimensions,Number),set(data.tiles,p => new Point(...p)),
                set(data.steps,ExportStep.valueOf));
        }
    }
    WorldExportSettings.Step = ExportStep;
    WorldExportSettings.EXPORT_EVERYTHING = Object.freeze(new WorldExportSettings());
    // Export settings retain their mutable Java Set references. Synchronise
    // changes (including edits to Points) only at save and export boundaries.
    const selectionState = new WeakMap();
    const packState = new WeakMap(), projectFiles = new WeakSet();
    function packEntries(files) {
        return files == null ? null : Array.from(files, file => {
            if (!(file instanceof File)) throw new TypeError("Expected a data pack File");
            return [file.getPath(), !projectFiles.has(file)];
        });
    }
    function syncIcons() {
        for (const [layer,state] of layerIcons) {
            const revision=state.image.revision ?? 0;
            if (revision!==state.revision) {
                call("storedIcon",layer.index,state.image.handle());
                state.revision=revision;
            }
        }
    }
    function syncWorld(world,exporting=false) {
        garden.flush(worlds.get(world));
        volumes.flush();
        for (const model of trackedModels) flushModel(model);
        entities.sync();
        worldBiomeSync.get(world)?.();
        worldGeneratorSync.get(world)?.(exporting);
        syncCombined(worlds.get(world));
        if (!exporting || platformBindings.bundled) syncObjectMembers(worlds.get(world));
        flushPaints();
        syncIcons();
        const packs = packState.get(world);
        if (packs) {
            const entries = packEntries(packs.files);
            const snapshot = JSON.stringify(entries);
            if (snapshot !== packs.snapshot) {
                call("setWorldDataPacks",worlds.get(world),entries);
                packs.snapshot = snapshot;
            }
        }
        world.setSpawnPoint(world.getSpawnPoint());
        const state = selectionState.get(world);
        if (!state) return;
        const snapshot = JSON.stringify(state.settings);
        if (snapshot !== state.snapshot) {
            call("setWorldExportSettings",worlds.get(world),state.settings);
            state.snapshot = snapshot;
        }
    }
    const worldMaterials = new WeakMap();
    const MaterialMode = enumType(["SIMPLE","BLOBS","NOISE","LAYERED"]);
    function mixedMaterial(m,rows) {
        if (m == null || m instanceof MixedMaterial) return resolvedMaterials.get(m) ?? m;
        Object.setPrototypeOf(m,MixedMaterial.prototype);
        const variation = NoiseSettings.from(m.variation);
        let id;
        function getId() {
            if (id === undefined) {
                const value = m.uuid===undefined ? call("materialId",m.reference,m.index) : m.uuid;
                id = value == null ? null : types.get("java.util.UUID").fromString(value);
            }
            return id;
        }
        function getMaterial(seed,x,y,z) {
            if (m.getMode() === MaterialMode.SIMPLE) return getRows()[0].material;
            return stateMaterial(call("sampleMaterial",m.reference,m.index,String(seed),[Number(x)|0,Number(y)|0,Math.fround(z)]));
        }
        function getRows() {
            return rows ??= call("materialRows",m.reference,m.index).map(({state,occurrence,scale}) =>
                new MaterialRow(stateMaterial(state),occurrence,scale));
        }
        Object.assign(m,{
            getId,getMaterial,"getMaterial(long,int,int,int)":getMaterial,"getMaterial(long,int,int,float)":getMaterial,
            getRows, getVariation: () => variation, getSingleMaterial: () => m.getMode() === MaterialMode.SIMPLE ? getRows()[0].material : null,
            getPatternHeight: () => m.getMode() === MaterialMode.LAYERED ? getRows().reduce((n,r) => n+r.occurrence,0) : 0,
            getScale: () => m.scale ?? 1, isRepeat: () => !!m.repeat,
            getLayerXSlope: () => m.xSlope ?? 0, getLayerYSlope: () => m.ySlope ?? 0,
            getName: () => m.name, getColour: () => m.colour ?? null, getBiome: () => m.biome ?? -1,
            getMode: () => MaterialMode.valueOf(m.mode ?? "SIMPLE"), toString: () => m.name
        });
        // Constructors pass explicit rows. Only deserialisation runs readResolve.
        if (rows!==undefined) return m;
        const resolved=duplicateMaterials ? materialManager.registerAsNew(m) : materialManager.register(m);
        if (resolved!==m) resolvedMaterials.set(m,resolved);
        return resolved;
    }
    function install(world,material,slot) {
        const index = worlds.get(world);
        if (index == null) throw new Error("world not set");
        let paletteIndex;
        if (material == null || material.reference != null)
            paletteIndex = call("installReference",index,material?.reference ?? null,slot);
        else if (material.material)
            paletteIndex = call("installSimple",index,material.name,material.material,slot);
        else paletteIndex = call("installTerrain",index,material.index,slot);
        worldMaterials.get(world)[Terrain.VALUES[paletteIndex].getCustomTerrainIndex()] = material;
        return paletteIndex;
    }
    let historyDefaults;
    const historyLists = new WeakMap(), historyRefs = new WeakMap();
    class HistoryEntry {
        constructor(key,...args) {
            historyDefaults ??= call("historyDefaults");
            Object.assign(this, historyDefaults, {key:Number(key)|0,timestamp:Date.now(),
                args:args.length ? args : null});
            Object.freeze(this);
        }
        getText() {
            const {key,args,wpVersion} = this;
            switch (key) {
                case HistoryEntry.WORLD_LEGACY_PRE_0_2: return "World created with WorldPainter older than 0.2";
                case HistoryEntry.WORLD_LEGACY_PRE_2_0_0: return "World created with WorldPainter older than 2.0.0";
                case HistoryEntry.WORLD_CREATED: return `World created with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_IMPORTED_FROM_MINECRAFT_MAP: return `World imported from Minecraft map ${args[0]} at ${args[1]} with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_IMPORTED_FROM_HEIGHT_MAP: return `World imported from height map ${args[0]} with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_RECOVERED: return `World recovered from corrupted file with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_LOADED: return `World loaded from file ${args[0]}`;
                case HistoryEntry.WORLD_SAVED: return `World saved to file ${args[0]}`;
                case HistoryEntry.WORLD_EXPORTED_FULL: return `World fully exported as Minecraft map named ${args[0]} at ${args[1]} with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_EXPORTED_PARTIAL: return `World partially exported as Minecraft map named ${args[0]} at ${args[1]} with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_MERGED_FULL: return `World fully merged with Minecraft map named ${args[0]} at ${args[1]} with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_MERGED_PARTIAL: return `World partially merged with Minecraft map named ${args[0]} at ${args[1]} with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_DIMENSION_ADDED: return `Dimension ${args[0]} added to world`;
                case HistoryEntry.WORLD_DIMENSION_REMOVED: return `Dimension ${args[0]} removed from world`;
                case HistoryEntry.WORLD_TILES_ADDED: return `${args[1]} tiles added to dimension ${args[0]}`;
                case HistoryEntry.WORLD_TILES_REMOVED: return `${args[1]} tiles removed from dimension ${args[0]}`;
                case HistoryEntry.WORLD_DIMENSION_SHIFTED_HORIZONTALLY: return `Dimension ${args[0]} shifted ${args[1]} blocks east and ${args[2]} blocks south`;
                case HistoryEntry.WORLD_DIMENSION_SHIFTED_VERTICALLY: return `Dimension ${args[0]} shifted ${args[1]} blocks up`;
                case HistoryEntry.WORLD_DIMENSION_ROTATED: return `Dimension ${args[0]} rotated ${args[1]} degrees`;
                case HistoryEntry.WORLD_MIN_HEIGHT_CHANGED: return `Minimum height of world changed to ${args[0]}`;
                case HistoryEntry.WORLD_MAX_HEIGHT_CHANGED: return `Maximum height of world changed to ${args[0]}`;
                case HistoryEntry.WORLD_HEIGHT_MAP_IMPORTED_TO_DIMENSION: return `Height map ${args[1]} imported into dimension ${args[0]}`;
                case HistoryEntry.WORLD_MASK_IMPORTED_TO_DIMENSION: return `Mask ${args[1]} imported into dimension ${args[0]} as layer ${args[2]}`;
                case HistoryEntry.WORLD_RECOVERED_FROM_AUTOSAVE: return `World recovered from autosave with WorldPainter ${wpVersion}`;
                case HistoryEntry.WORLD_RETARGETED: return `World retargeted from map format ${args[0]} to ${args[1]}`;
                case HistoryEntry.WORLD_DIMENSION_SCALED: return `Dimension ${args[0]} scaled by ${args[1]}%`;
                default: return `Unknown event ID ${key} by WorldPainter ${key} (${wpVersion})`;
            }
        }
    }
    Object.assign(HistoryEntry, {
        WORLD_LEGACY_PRE_0_2: 1,
        WORLD_LEGACY_PRE_2_0_0: 2,
        WORLD_CREATED: 3,
        WORLD_IMPORTED_FROM_MINECRAFT_MAP: 4,
        WORLD_IMPORTED_FROM_HEIGHT_MAP: 5,
        WORLD_RECOVERED: 6,
        WORLD_LOADED: 7,
        WORLD_SAVED: 8,
        WORLD_EXPORTED_FULL: 9,
        WORLD_EXPORTED_PARTIAL: 10,
        WORLD_MERGED_FULL: 11,
        WORLD_MERGED_PARTIAL: 12,
        WORLD_DIMENSION_ADDED: 13,
        WORLD_DIMENSION_REMOVED: 14,
        WORLD_TILES_ADDED: 15,
        WORLD_TILES_REMOVED: 16,
        WORLD_DIMENSION_SHIFTED_HORIZONTALLY: 17,
        WORLD_DIMENSION_SHIFTED_VERTICALLY: 18,
        WORLD_DIMENSION_ROTATED: 19,
        WORLD_MAX_HEIGHT_CHANGED: 20,
        WORLD_HEIGHT_MAP_IMPORTED_TO_DIMENSION: 21,
        WORLD_MASK_IMPORTED_TO_DIMENSION: 22,
        WORLD_RECOVERED_FROM_AUTOSAVE: 23,
        WORLD_MIN_HEIGHT_CHANGED: 24,
        WORLD_RETARGETED: 25,
        WORLD_DIMENSION_SCALED: 26,
    });
    function historyData(entry) {
        if (!(entry instanceof HistoryEntry)) throw new TypeError("Expected HistoryEntry");
        const args = (entry.args ?? []).map(v => v instanceof File ? {file:v.getPath()} : v);
        return {...entry,args};
    }
    function worldHistory(world) {
        if (!historyLists.has(world)) {
            const entries = call("worldHistory",worlds.get(world));
            historyLists.set(world,ArrayList.from(entries, ({original,args,...fields}) => {
                const entry = Object.create(HistoryEntry.prototype);
                Object.assign(entry,fields,{args:args.length ? args.map(v =>
                    v?.file != null ? new File(v.file) : v) : null});
                Object.freeze(entry);
                historyRefs.set(entry,{world,original,snapshot:JSON.stringify(historyData(entry))});
                return entry;
            }));
        }
        return historyLists.get(world);
    }
    function savedHistory(world) {
        return historyLists.get(world)?.map(entry => {
            const ref = historyRefs.get(entry), data = historyData(entry);
            return ref?.world === world && ref.snapshot === JSON.stringify(data) ? ref.original : data;
        }) ?? null;
    }
    class World2 {
        constructor(platform,minOrSeed,maxOrFactory) {
            const factory=typeof maxOrFactory==="object" ? maxOrFactory : null;
            const world=wrapWorld(call("newWorld",platform.id,
                factory ? factory.getMinHeight() : Number(minOrSeed),
                factory ? factory.getMaxHeight() : Number(maxOrFactory)));
            if (factory) world.addDimension(new Dimension(world,"Surface",minOrSeed,factory,Anchor.NORMAL_DETAIL));
            return world;
        }
        getClass() { return World2; }
    }
    class Dimension {
        constructor(world,name,minecraftSeed,factory,anchor,init=true) {
            const wi=worlds.get(world);
            if (wi==null || !(anchor instanceof Anchor)) throw new TypeError("Expected a world and dimension anchor");
            const min=factory.getMinHeight(), max=factory.getMaxHeight();
            const slot=call("newDimension",wi,anchor,String(name),String(factory.getSeed()),
                String(BigInt.asIntN(64,BigInt(minecraftSeed))),[min,max,factory.getWaterHeight()],
                factory.isFloodWithLava(),!!init);
            const resources=init ? ResourceSettings.defaultSettings(world.getPlatform(),anchor,min,max) : null;
            const d=dimension(wi,anchor,slot,resources);
            themes.attach(d,factory);
            return d;
        }
        getClass() { return Dimension; }
    }
    class DimensionSnapshot extends Dimension {
        getClass() { return DimensionSnapshot; }
    }
    function wrapWorld({index,metadata}) {
        let header=projectIO.header(metadata);
        const props = call("worldProperties",index);
        let changes=0;
        const anchors = props.anchors.map(Anchor.from);
        const dimensions = new Map();
        const update = (key,value) => call("worldSet",index,key,value);
        const border = new BorderSettings(props.border,update);
        function resolve(value) {
            if (value == null) return null;
            if (typeof value === "object") return anchors.find(a => a.equals(value)) ?? null;
            const i = Number(value);
            if (!Number.isInteger(i) || i < -3 || i > 2) return null;
            return anchors.find(a => a.role === Role.DETAIL && a.id === 0 && (a.invert ? ~a.dim : a.dim) === i) ?? null;
        }
        let spawn = new Point(...props.spawnPoint);
        let spawnDim = props.spawnPointDimension && Anchor.from(props.spawnPointDimension);
        function transformSpawn(transform) {
            const old=spawn;
            spawn=transform.transform(old);
            update("spawnPoint",coordinates(spawn));
            support.firePropertyChange("spawnPoint",old,spawn);
        }
        const world = {
            getName: () => props.name,
            getMetadata: () => header,
            setMetadata(value) { header=value; },
            getChangeNo() {
                let total=changes+border.getChangeNo();
                for (const d of dimensions.values()) total+=d.getChangeNo();
                return total;
            },
            getGenerator: ()=>world.getDimension(Anchor.NORMAL_DETAIL).getGenerator().getType(),
            getGeneratorOptions: ()=>world.getDimension(Anchor.NORMAL_DETAIL).getGenerator()?.getName?.() ?? null,
            getHistory: () => worldHistory(world),
            addHistoryEntry(key,...args) {
                worldHistory(world).add(new HistoryEntry(key,...args));
            },
            setName(n) {
                if (n == null) throw new TypeError("name required");
                update("name",String(n));
                props.name = String(n);
            },
            getMinHeight: () => props.minHeight,
            getMaxHeight: () => props.maxHeight,
            setMinHeight(n) { update("minHeight",n|0); props.minHeight=n|0; },
            setMaxHeight(n) { update("maxHeight",n|0); props.maxHeight=n|0; },
            getPlatform: () => Platform.getById(props.platform),
            setPlatform(platform) {
                if (!(platform instanceof Platform)) throw new TypeError("Expected Platform");
                update("platform",platform.id);
                props.platform=platform.id;
            },
            getTileCoordinates(x,y) {
                const [u,v] = coordinates(x,y);
                return new Point(u>>7,v>>7);
            },
            getBorderSettings: () => border,
            getDataPacks() {
                if (!packState.has(world)) {
                    const paths = call("worldDataPacks", index);
                    const files = paths == null ? null : ArrayList.from(paths, path => {
                        const file = new File(path);
                        projectFiles.add(file);
                        return file;
                    });
                    packState.set(world,{files,snapshot:JSON.stringify(packEntries(files))});
                }
                return packState.get(world).files;
            },
            setDataPacks(files) { packState.set(world,{files:files ?? null}); },
            getExportSettings() {
                if (!selectionState.has(world)) {
                    const settings = WorldExportSettings.from(call("worldExportSettings",index));
                    selectionState.set(world,{settings,snapshot:JSON.stringify(settings)});
                }
                return selectionState.get(world).settings;
            },
            setExportSettings(settings) {
                if (settings != null && !(settings instanceof WorldExportSettings)) throw new TypeError("Expected WorldExportSettings");
                selectionState.set(world,{settings:settings ?? null});
            },
            getGameType: () => GameType.valueOf(props.gameType),
            setGameType(mode) {
                const key = GameType.valueOf(mode).name();
                update("gameType",key);
                props.gameType = key;
            },
            getDifficulty: () => props.difficulty,
            setDifficulty(n) { update("difficulty",Number(n)); props.difficulty = Number(n); },
            getUpIs: () => Direction.valueOf(props.upIs),
            setUpIs(direction) {
                update("upIs",direction.name());
                props.upIs=direction.name();
            },
            transform(first,second,third) {
                if (first instanceof Anchor) {
                    world.getDimension(first).transform(second,third);
                    if (first.equals(Anchor.NORMAL_DETAIL)) transformSpawn(second);
                    changes++;
                    return;
                }
                const all=Array.from(world.getDimensions());
                all.forEach((d,i)=>d.transform(first,second && {
                    setMessage:message=>second.setMessage(message),
                    setProgress:f=>second.setProgress(Math.fround((i+f)/all.length))
                }));
                transformSpawn(first);
                const old=world.getUpIs(), next=first.inverseTransform(old);
                update("upIs",next.name());
                props.upIs=next.name();
                support.firePropertyChange("upIs",old,next);
                changes++;
            },
            clearLayerData(layer) { for (const d of world.getDimensions()) d.clearLayerData(layer); },
            getSpawnPoint: () => spawn,
            setSpawnPoint(p) {
                update("spawnPoint",coordinates(p));
                spawn = p;
            },
            getSpawnPointDimension: () => spawnDim,
            setSpawnPointDimension(a) {
                update("spawnPointDimension",a ?? null);
                spawnDim = a ?? null;
            },
            isDimensionPresent: a => resolve(a) !== null,
            getDimension(value) {
                const a = resolve(value);
                if (!a) return null;
                if (!dimensions.has(a)) dimensions.set(a,dimension(index,a));
                return dimensions.get(a);
            },
            addDimension(d) {
                if (d instanceof DimensionSnapshot) readOnlySnapshot();
                const a=d.getAnchor(), route=dimensionIds.get(d);
                if (resolve(a)) throw new Error("Dimension "+a+" already exists");
                if (d.getMinHeight()<props.minHeight || d.getMaxHeight()>props.maxHeight)
                    throw new Error("Dimension outside world build limits");
                if (route?.[0]!==index) throw new Error("Dimension belongs to another world");
                call("attachDimension",index,route[1],a.dim===0 && d.getTileFactory()?.getWaterHeight()<32);
                route[1]=a;
                anchors.push(a);
                dimensions.set(a,d);
                if (!a.equals(Anchor.NORMAL_DETAIL)) world.addHistoryEntry(HistoryEntry.WORLD_DIMENSION_ADDED,d.getName());
            },
            removeDimension(value) {
                const a=resolve(value);
                if (!a) throw new Error("No such dimension "+value);
                const d=world.getDimension(a);
                const loose=call("removeDimension",index,a);
                dimensionIds.get(d)[1]={...a,loose};
                anchors.splice(anchors.indexOf(a),1);
                dimensions.delete(a);
                changes++;
                world.addHistoryEntry(HistoryEntry.WORLD_DIMENSION_REMOVED,d.getName());
                return d;
            },
            getDimensions: () => new HashSet(anchors.map(a => world.getDimension(a))),
            getDimensionsWithRole(role,invert,id) {
                const result=new LinkedHashSet(anchors
                    .filter(a => a.role === Role.valueOf(role) && a.invert === !!invert && a.id === Number(id))
                    .sort((a,b)=>a.dim-b.dim).map(a => world.getDimension(a)));
                result.locked=true;
                return result;
            }
        };
        for (const key of ["importedFrom","mergedWith"]) {
            const suffix=key[0].toUpperCase()+key.slice(1);
            let file=props[key]==null ? null : new File(props[key]);
            world["get"+suffix]=()=>file;
            world["set"+suffix]=value=>{
                if (value!=null && !(value instanceof File)) throw new TypeError("Expected File");
                update(key,value?.getPath() ?? null);
                file=value ?? null;
            };
        }
        for (const key of ["allowCheats","mapFeatures","createGoodiesChest","allowMerging","extendedBlockIds","askToConvertToAnvil","askToRotate"]) {
            const suffix = key[0].toUpperCase()+key.slice(1);
            world["is"+suffix] = () => props[key];
            world["set"+suffix] = value => { update(key,!!value); props[key] = !!value; };
        }
        const originalMaterials=call("mixedMaterials",index);
        const materials=originalMaterials.map(m=>mixedMaterial(m));
        worldMaterials.set(world,materials);
        function checkSlot(i) {
            if (!Number.isInteger(i) || i<0 || i>=materials.length) throw new RangeError("Invalid mixed material index");
        }
        world.getMixedMaterial = i => { checkSlot(Number(i)); return materials[Number(i)]; };
        const support=beans.watch(world,["name","createGoodiesChest","spawnPoint","importedFrom","mapFeatures",
            "gameType","minHeight","maxHeight","platform","askToConvertToAnvil","askToRotate","upIs",
            "allowCheats","extendedBlockIds","difficulty","exportSettings","mergedWith","dataPacks",
            "spawnPointDimension"],()=>{ changes++; });
        world.setMixedMaterial = (i,m) => {
            i=Number(i);
            checkSlot(i);
            if (m!=null && !(m instanceof MixedMaterial)) throw new TypeError("Expected MixedMaterial");
            const old=materials[i];
            if (beans.equal(old,m)) return;
            install(world,m ?? null,i+1);
            changes++;
            support.fireIndexedPropertyChange("mixedMaterial",i,old,m ?? null);
        };
        Object.setPrototypeOf(world,World2.prototype);
        worlds.set(world, index);
        // Mirror readResolve in the native graph used by save and export.
        materials.forEach((material,i)=>{
            if (material!==originalMaterials[i]) install(world,material,i+1);
        });
        attributes.bind(world,(key,edit)=>call("worldAttribute",index,key,edit),()=>{ changes++; },true);
        worldBiomeSync.set(world,()=>{
            for (const d of dimensions.values()) biomeSync.get(d)?.();
        });
        worldGeneratorSync.set(world,exporting=>{
            attributes.flush(world);
            for (const d of dimensions.values()) {
                attributes.flush(d);
                generators.flush(d);
                // Detail exports read the painted tiles directly. Master and
                // floor dimensions may still have to generate missing tiles.
                themes.flush(d,exporting && d.getAnchor().role===Role.DETAIL);
                beans.overlays.get(d).flush();
            }
        });
        worldObjects.set(index, world);
        return world;
    }
    const EdgeShape = enumType(["SHEER","LINEAR","SMOOTH","ROUNDED"]);
    const LayerAnchor = enumType(["BEDROCK","TERRAIN","TOP_OF_LAYER"]);
    // Java keeps a shared BufferedImage, but clones it when cloning the layer.
    // Send PNG bytes to WorldIO only when an image changes.
    const patternedLayers=new Map(), layerIcons=new Map();
    let paintRevision=0;
    function solidColour(paint) {
        if (paint instanceof BufferedImage || paint==null) return -1;
        if (!(paint instanceof Color)) throw new TypeError("Expected Color or BufferedImage");
        return paint.getRGB();
    }
    function withPattern(layer,paint) {
        if (paint instanceof BufferedImage) layer.setPaint(paint);
        return layer;
    }
    function clonePaint(layer) {
        const paint=layer.getPaint();
        return paint instanceof BufferedImage ? BufferedImage.fromCanvas(paint.width,paint.height,call("cloneImage",paint.handle())) : paint;
    }
    function flushPaints() {
        for (const [layer,state] of patternedLayers) {
            const revision=state.image.revision ?? 0;
            if (revision!==state.revision) {
                call("setLayerPattern",layer.index,state.image.handle());
                state.revision=revision;
                paintRevision++;
            }
        }
    }
    class PaintRenderer {
        constructor(paint,opacity) {
            this.opacity=Math.fround(opacity);
            if (this.opacity<0 || this.opacity>1) throw new RangeError("opacity "+this.opacity);
            if (paint==null) throw new TypeError("paint");
            this.colour=solidColour(paint);
            this.w=this.h=-1;
            this.red=this.green=this.blue=this.alpha=null;
            if (!(paint instanceof BufferedImage)) return;
            const w=this.w=paint.getWidth(), h=this.h=paint.getHeight();
            const size=w*h;
            this.red=new Int32Array(size);
            this.green=new Int32Array(size);
            this.blue=new Int32Array(size);
            this.alpha=new Float32Array(size);
            // PaintRenderer exposes these arrays and uses the width as
            // the stride for its X-major index, including non-square paints.
            for (let x=0;x<w;x++) for (let y=0;y<h;y++) {
                const i=x*w+y;
                if (i>=size) throw new RangeError("PaintRenderer index "+i);
                const argb=paint.getRGB(x,y);
                this.red[i]=argb>>>16&255;
                this.green[i]=argb>>>8&255;
                this.blue[i]=argb&255;
                this.alpha[i]=(argb>>>24)/255;
            }
        }
        getPixelColour(x,y,base,value) {
            const v=typeof value==="boolean" ? (value?15:0) : value|0;
            if (v<=0) return base;
            const f=Math.fround;
            if (this.red) {
                const mod=(n,d)=>((n%d)+d)%d;
                const i=mod(x,this.w)*this.w+mod(y,this.h);
                const a=f(f(f(this.alpha[i]*this.opacity)*v)/15);
                const blend=(channel,shift)=>Math.round(f(f(a*channel[i])+f(f(1-a)*(base>>>shift&255))));
                return blend(this.red,16)<<16 | blend(this.green,8)<<8 | blend(this.blue,0);
            }
            const weight=this.opacity<1 ? Math.round(f(f(v*this.opacity)*256/15)) : Math.trunc(v*256/15);
            const mix=shift=>(((this.colour>>>shift&255)*weight+(base>>>shift&255)*(256-weight))>>8);
            return mix(16)<<16 | mix(8)<<8 | mix(0);
        }
    }
    for (const key of ["w","h","colour","red","green","blue","alpha","opacity"])
        PaintRenderer.prototype["get"+key[0].toUpperCase()+key.slice(1)]=function(){ return this[key]; };
    class CustomLayer extends Layer {
        getActions() { return null; }
        setMinMaxHeight() {}
        getRenderer() { return this.renderer ??= new PaintRenderer(this.getPaint(),this.getOpacity()); }
        getIcon() {
            if (layerIcons.has(this)) return layerIcons.get(this).image;
            const stored=this.hasIcon && call("layerIcon",this.index);
            let image;
            if (stored) image=BufferedImage.fromCanvas(...stored);
            else {
                const paint=this.getPaint();
                if (paint instanceof BufferedImage) image=paint;
                else {
                    image=new BufferedImage(16,16,BufferedImage.TYPE_INT_ARGB);
                    const g=image.createGraphics();
                    g.setColor(Color.BLACK);
                    g.fillRect(1,1,14,14);
                    g.setColor(paint);
                    g.fillRect(2,2,12,12);
                    g.dispose();
                }
            }
            layerIcons.set(this,{image,revision:stored ? 0 : -1});
            return image;
        }
        get settings() { return this.cover ?? this.combined ?? this.config; }
        getPaint() {
            if (this.hasPattern && !patternedLayers.has(this)) {
                const data=call("layerPattern",this.index);
                if (data) patternedLayers.set(this,{image:BufferedImage.fromCanvas(...data),revision:0});
            }
            return patternedLayers.get(this)?.image ?? new Color(this.settings.colour);
        }
        setPaint(paint) {
            if (paint instanceof BufferedImage) {
                call("setLayerPattern",this.index,paint.handle());
                patternedLayers.set(this,{image:paint,revision:paint.revision ?? 0});
            } else {
                this.update("colour",solidColour(paint));
                if (this.hasPattern || patternedLayers.has(this)) call("setLayerPattern",this.index,null);
                patternedLayers.delete(this);
            }
            if (layerIcons.delete(this) || this.hasIcon) call("storedIcon",this.index,null);
            this.hasIcon=false;
            this.renderer=null;
            this.hasPattern=false;
            paintRevision++;
        }
        getOpacity() { return this.settings.opacity; }
        setOpacity(n) {
            n = Math.fround(n);
            if (!(n >= 0 && n <= 1)) throw new RangeError("Invalid opacity");
            this.update("opacity",n);
            this.renderer=null;
            paintRevision++;
        }
        getBiome() { return this.settings.biome; }
        setBiome(i) { this.update("biome",Number(i)|0); }
        getPalette() { return this.settings.palette; }
        setPalette(palette) { this.update("palette",palette == null ? null : String(palette)); }
        getPaletteIndex() { return this.settings.paletteIndex; }
        setPaletteIndex(i) { this.update("paletteIndex",i == null ? null : Number(i)|0); }
        isExport() { return this.settings.export; }
        setExport(value) { this.update("export",!!value); }
        isHide() { return this.settings.hide; }
        setHide(value) { this.update("hide",!!value); }
        getExportIndex() { return this.settings.exportIndex ?? null; }
        setExportIndex(i) { this.update("exportIndex",i == null ? null : Number(i)|0); }
    }
    CustomLayer.KEY_DIMENSION="org.pepsoft.worldpainter.dimension";
    // Keep the material separate from the scalar fields. Renaming a pocket
    // must not replace its mixed material or change its noise seed.
    function createCustom(config,material=null) {
        const {name,kind,description}=config;
        const {index,id}=call("newCustom",name,kind);
        call("customSettings",index,config);
        if (config.pockets) call("pocketMaterial",index,material);
        const priority={TunnelLayer:22,CliffCarver:24,CustomAnnotationLayer:65,UndergroundPocketsLayer:15}[kind];
        return wrapLayer({index,id,name,description,priority,size:config.pockets?"NIBBLE":"BIT",
            custom:config,material});
    }
    class ScalarLayer extends CustomLayer {
        constructor(name,description,paint,pockets=null,material=null) {
            const kind=new.target.name;
            return withPattern(createCustom({kind,name:String(name),description:description ?? null,pockets,
                colour:solidColour(paint),biome:-1,opacity:1,hide:false,export:kind!=="CustomAnnotationLayer",
                palette:"Custom Layers",paletteIndex:null,exportIndex:null},material),paint);
        }
        getType() { return this.config.kind; }
        update(key,value) {
            const next={...this.config,[key]:value};
            if (key==="name" && next.pockets) next.description="underground pockets of "+value;
            call("customSettings",this.index,next);
            this.config=next;
            this.name=next.name;
            this.description=next.description;
        }
        setName(name) { this.update("name",String(name)); }
        clone() {
            const pockets=this.config.pockets;
            return withPattern(createCustom({...this.config,hide:false,pockets:pockets && {...pockets}},this.material?.clone() ?? null),clonePaint(this));
        }
    }
    class CliffCarver extends ScalarLayer {}
    class CustomAnnotationLayer extends ScalarLayer {
        isExport() { return false; }
        setExport(value) { if (value) throw new Error("Custom annotations cannot be exported"); }
    }
    class UndergroundPocketsLayer extends ScalarLayer {
        constructor(name,material,terrain,frequency,minLevel,maxLevel,scale,paint) {
            frequency|=0; minLevel|=0; maxLevel|=0; scale|=0;
            if (frequency<1 || frequency>1000) throw new RangeError("frequency < 1 or > 1000");
            if (scale<0) throw new RangeError("scale < 0");
            if (maxLevel<minLevel) throw new RangeError("maxLevel < "+minLevel);
            if (material!=null && !(material instanceof MixedMaterial)) throw new TypeError("Expected MixedMaterial");
            super(name,"underground pockets of "+name,paint,{frequency,minLevel,maxLevel,scale,
                terrain:terrain==null?null:Terrain.valueOf(terrain.name()).name()},material);
        }
        getType() { return "Underground Pockets"; }
        getMaterial() { return this.material; }
        setMaterial(material) {
            if (material!=null && !(material instanceof MixedMaterial)) throw new TypeError("Expected MixedMaterial");
            call("pocketMaterial",this.index,material ?? null);
            this.material=material ?? null;
        }
        getTerrain() {
            const t=this.config.pockets.terrain;
            return t==null ? null : Terrain.valueOf(t);
        }
        setTerrain(t) { this.update("pockets",{...this.config.pockets,terrain:t==null?null:Terrain.valueOf(t.name()).name()}); }
    }
    // Java validates the ranges at construction. Setters allow intermediate values.
    for (const key of ["frequency","scale","minLevel","maxLevel"]) {
        const suffix=key[0].toUpperCase()+key.slice(1);
        UndergroundPocketsLayer.prototype["get"+suffix]=function() { return this.config.pockets[key]; };
        UndergroundPocketsLayer.prototype["set"+suffix]=function(n) { this.update("pockets",{...this.config.pockets,[key]:n|0}); };
    }
    const scalarTypes={CliffCarver,CustomAnnotationLayer,UndergroundPocketsLayer};
    const combinedLayers = new Set();
    // Java retains the actual List and Map passed to its setters. Capture
    // their current contents when a native operation consumes the definition.
    function syncCombined(wi,explicit=null) {
        if (!combinedLayers.size && !tunnels.pending.size) return;
        const defs = [];
        for (const layer of combinedLayers) {
            if (!layer.members) continue;
            const {layers,factors} = layer.members;
            defs.push([layer.index,layer.combined,Array.from(layers,l => l.index),
                Array.from(factors,([child,factor]) => [child.index,Math.fround(factor)])]);
        }
        for (const layer of tunnels.pending) defs.push(layer.definition());
        if (defs.length) call("syncCombined",wi,defs,explicit);
    }
    class CombinedLayer extends CustomLayer {
        constructor(name,description,paint) {
            name = String(name);
            const {id,index} = call("newCombined",name);
            const combined = {name,description:description ?? null,colour:solidColour(paint),
                biome:-1,opacity:1,hide:false,export:true,exportIndex:null,palette:"Custom Layers",
                paletteIndex:null,terrain:null,paint:true};
            const layer = wrapLayer({index,id,name,description,combined,priority:55,size:"NIBBLE"});
            layer.members = {layers:readOnlyList([]),factors:fixedMap(),present:false,material:null};
            return withPattern(layer,paint);
        }
        getType() { return "Combined Layer"; }
        getActions() {
            const layer=this, values=new HashMap([["Name","Apply"]]);
            return new ArrayList([{
                getValue:key=>values.get(key),putValue:(key,value)=>values.put(key,value),
                actionPerformed() {
                    const dimension=values.get(CustomLayer.KEY_DIMENSION);
                    if (dimension?.getAllLayers(false).contains(layer)) layer.apply(dimension);
                }
            }]);
        }
        readMembers() {
            if (!this.members) {
                const data = call("combinedMembers",this.index);
                this.members = {layers:ArrayList.from(data.layers,wrapLayer),
                    factors:new HashMap(data.factors.map(([l,f]) => [wrapLayer(l),f])),
                    present:data.present,material:mixedMaterial(data.material)};
            }
            return this.members;
        }
        update(key,value) { this.readMembers(); this.combined[key] = value; }
        getLayers() { return this.readMembers().layers; }
        setLayers(layers) {
            if (layers == null) throw new TypeError("layers");
            let i = 0;
            for (const l of layers) {
                if (l == null || l.index == null) throw new TypeError("Invalid layer at "+i);
                i++;
            }
            this.readMembers().layers = layers;
        }
        getFactors() { return this.readMembers().factors; }
        setFactors(factors) {
            if (!(factors instanceof Map)) throw new TypeError("Expected layer factor map");
            this.readMembers().factors = factors;
        }
        getTerrain() { return this.combined.terrain == null ? null : Terrain.valueOf(this.combined.terrain); }
        setTerrain(t) { this.update("terrain",t == null ? null : Terrain.valueOf(t.name()).name()); }
        isApplyTerrainAndBiomeOnExport() { return this.combined.paint; }
        setApplyTerrainAndBiomeOnExport(value) { this.update("paint",!!value); }
        setName(name) { this.update("name",String(name)); this.name = String(name); }
        restoreCustomTerrain() {
            const {present,material} = this.readMembers();
            if (!present) return !this.getTerrain()?.isCustom();
            if (material != null) {
                let slot = customMaterials.findIndex(m => material.equals(m));
                if (slot < 0) slot = customMaterials.indexOf(null);
                if (slot >= 0) {
                    Terrain.setCustomMaterial(slot,material);
                    this.setTerrain(Terrain.getCustomTerrain(slot));
                    return true;
                }
            }
            this.setTerrain(null);
            return false;
        }
        clone() {
            const copy = new CombinedLayer(this.name,this.description,clonePaint(this));
            Object.assign(copy.combined,this.combined,{hide:false});
            const members = this.readMembers();
            copy.members = {...members,layers:new ArrayList(members.layers),factors:new HashMap(members.factors)};
            return copy;
        }
        apply(target,selected=null) {
            const single=target instanceof Tile;
            const d=single ? target.d : target;
            if (d instanceof DimensionSnapshot) readOnlySnapshot();
            const state=combinedTargets.get(d);
            const run=(dimension,coords)=>{
                const [wi,anchor]=dimensionIds.get(dimension);
                syncCombined(wi,this.index);
                if (coords?.length===1) undo.edit(dimension,...coords[0]);
                else undo.edit(dimension);
                const result=call("applyCombined",wi,anchor,this.index,coords);
                result.added=result.added.map(wrapLayer);
                return result;
            };
            // CombinedLayer uses getTile, not getTileForEditing. It inhibits
            // each tile itself even inside an existing dimension edit batch.
            if (!single && !state.observed()) {
                const result=run(d,selected==null ? null : Array.from(selected,p=>coordinates(p)));
                state.count(result.terrain+result.layers);
                if (result.failure) throw new Error(result.failure);
                return new HashSet(result.added);
            }
            const added=new HashSet();
            const applyTile=tile=>{
                if (!tile) return;
                const result=run(tile.d,[[tile.x,tile.y]]);
                if (result.terrain || result.layers) {
                    tile.inhibitEvents();
                    try {
                        if (result.terrain) events.notify(tile,"terrainChanged");
                        if (result.biome) events.notify(tile,"layerDataChanged",builtins.get("Biome"));
                        for (const layer of result.added) {
                            // A child counts as added even when a setter
                            // skipped a default value on an absent buffer.
                            if (tile.hasLayer(layer)) events.notify(tile,"layerDataChanged",layer);
                        }
                        if (!result.failure) events.notify(tile,"layerDataChanged",this);
                    } finally { tile.releaseEvents(); }
                }
                if (result.failure) throw new Error(result.failure);
                added.addAll(result.added);
            };
            if (single) applyTile(target);
            else if (selected==null) for (const tile of d.getTiles()) applyTile(tile);
            else for (const point of selected) applyTile(d.getTile(point));
            // Java accumulates the per-tile sets into a new HashSet.
            return new HashSet(events.orderedLayers(added));
        }
    }
    class GroundCoverLayer extends CustomLayer {
        constructor(name,material,paint) {
            if (!(material instanceof MixedMaterial)) throw new TypeError("Expected MixedMaterial");
            const colour = solidColour(paint);
            const {id,index} = call("newCover",String(name),material,colour);
            return withPattern(wrapLayer({name:String(name),id,index,size:"BIT",priority:30,
                description:"a layer of "+material.getName()+" on top of the terrain",
                cover:{material,colour,biome:-1,opacity:1,hide:false,export:true,palette:"Custom Layers",paletteIndex:null,
                    anchor:"TERRAIN",shape:"SHEER",smooth:false,noise:null,width:1,thickness:1}}),paint);
        }
        getType() { return "Ground Cover"; }
        clone() {
            const copy = new GroundCoverLayer(this.name,this.getMaterial().clone(),clonePaint(this));
            copy.setThickness(this.getThickness());
            copy.setEdgeWidth(this.getEdgeWidth());
            copy.setLayerAnchor(this.getLayerAnchor());
            copy.setEdgeShape(this.getEdgeShape());
            copy.setSmooth(this.isSmooth());
            copy.setNoiseSettings(this.getNoiseSettings()?.clone() ?? null);
            copy.setExportIndex(this.getExportIndex());
            copy.setExport(this.isExport());
            copy.setBiome(this.getBiome());
            copy.setPalette(this.getPalette());
            copy.setPaletteIndex(this.getPaletteIndex());
            copy.setOpacity(this.getOpacity());
            return copy;
        }
        getLayerAnchor() { return LayerAnchor.valueOf(this.cover.anchor); }
        getEdgeShape() { return EdgeShape.valueOf(this.cover.shape); }
        getNoiseSettings() { return this.cover.noise; }
        isSmooth() { return this.cover.smooth; }
        getMaterial() { return this.cover.material; }
        getThickness() { return this.cover.thickness; }
        getEdgeWidth() { return this.cover.width; }
        update(key,value) {
            call("layerProperty",this.index,key,value);
            this.cover[key === "edgeWidth" ? "width" : key] = value;
        }
        setMaterial(material) {
            if (!(material instanceof MixedMaterial)) throw new TypeError("Expected MixedMaterial");
            this.update("material",material);
        }
        setLayerAnchor(a) { this.update("anchor",LayerAnchor.valueOf(a).name()); }
        setEdgeShape(shape) { this.update("shape",EdgeShape.valueOf(shape).name()); }
        setSmooth(value) { this.update("smooth",!!value); }
        setEdgeWidth(width) { this.update("edgeWidth",Number(width)|0); }
        setNoiseSettings(value) {
            if (value != null && !(value instanceof NoiseSettings)) throw new TypeError("Expected NoiseSettings");
            const previous = this.cover.noise;
            this.update("noise",value ?? null);
            previous?.listeners.delete(this);
            this.observeNoise();
        }
        observeNoise() {
            this.cover.noise?.listeners.set(this,n => this.update("noise",n));
        }
        setName(value) {
            call("layerProperty",this.index,"name",String(value));
            this.name = String(value);
            this.describe();
        }
        setThickness(n) { this.update("thickness",Number(n)|0); this.describe(); }
        describe() { this.description = "a "+this.cover.thickness+" block layer of "+this.name+" on top of the terrain"; }
    }
    GroundCoverLayer.LayerAnchor = LayerAnchor;
    GroundCoverLayer.EdgeShape = EdgeShape;
    function wrapLayer(data) {
        if (layerHandles.has(data.index)) return layerHandles.get(data.index);
        const {value,...metadata}=data;
        const layer=Object.assign(Object.create(Layer.prototype),{discrete:false},metadata);
        layerHandles.set(data.index,layer);
        if (layer.custom) {
            Object.setPrototypeOf(layer,scalarTypes[layer.custom.kind].prototype);
            layer.config=layer.custom;
            delete layer.custom;
            if (layer.config.pockets) {
                const material=layer.legacy ? MixedMaterial.create(platforms[1],stateMaterial(layer.legacy)) : mixedMaterial(layer.material);
                if (material!==layer.material) layer.setMaterial(material);
            }
        } else if (layer.objectLayer) {
            Object.setPrototypeOf(layer,Bo2Layer.prototype);
            layer.config = layer.objectLayer;
            delete layer.objectLayer;
        } else if (layer.plants) {
            Object.setPrototypeOf(layer,PlantLayer.prototype);
            layer.config = layer.plants;
            delete layer.plants;
            layer.config.settings = layer.config.settings.map(v => v && Object.assign(new PlantSettings(),v));
            for (const v of layer.config.settings) if (v) v.observe(layer);
        } else if (layer.combined) {
            Object.setPrototypeOf(layer,CombinedLayer.prototype);
            combinedLayers.add(layer);
        } else if (layer.cover) {
            Object.setPrototypeOf(layer,GroundCoverLayer.prototype);
            const material = layer.cover.legacy
                ? MixedMaterial.create(platforms[1],stateMaterial(layer.cover.legacy))
                : mixedMaterial(layer.cover.material);
            if (material!==layer.cover.material) layer.setMaterial(material);
            layer.cover.noise = NoiseSettings.from(layer.cover.noise);
            layer.observeNoise();
        }
        return layer;
    }
    // Filter.and prepends the argument. CombinedFilter.and appends it.
    // Preserve the original filter objects so later setDimension calls apply.
    function asFilter(value) {
        return value==null || value instanceof Filter ? value : new Filter(value);
    }
    class Filter {
        constructor(implementation) {
            if (implementation===undefined && new.target!==Filter) return;
            const fn=typeof implementation==="function" ? implementation :
                implementation?.modifyStrength?.bind(implementation);
            if (typeof fn!=="function") throw new TypeError("Expected Filter.modifyStrength");
            this.modifyStrength=(x,y,strength)=>Math.fround(fn(x|0,y|0,Math.fround(strength)));
        }
        getClass() { return this.constructor; }
        static build(d) { return new FilterBuilder(d); }
        and(other) {
            return new CombinedFilter(other instanceof CombinedFilter ? [...other.children,this] : [other,this]);
        }
        modifyStrength(x,y,strength) {
            return call("modifyStrength",this.specs(),[x|0,y|0,Math.fround(strength)]);
        }
    }
    class CombinedFilter extends Filter {
        constructor(children) { super(); this.children = Array.from(children,asFilter); }
        and(other) { return new CombinedFilter([...this.children,other]); }
        getFilters() { return readOnlyList(this.children); }
        modifyStrength(x,y,strength) {
            strength=Math.fround(strength);
            for (const filter of this.children) {
                if (strength<=0) return 0;
                strength=Math.fround(filter.modifyStrength(x,y,strength));
            }
            return strength;
        }
        specs() {
            const stages=[];
            for (const child of this.children) {
                const specs=child?.specs?.();
                if (specs==null) return null;
                stages.push(...specs);
            }
            return stages;
        }
    }
    class MaskFilter extends Filter {
        constructor(image,x,y) { super(); this.image = image; this.x = x|0; this.y = y|0; }
        modifyStrength(x,y,strength) {
            // The raster predicate passes the caller's float through unchanged.
            // CombinedFilter performs its own nonpositive strength check.
            return super.modifyStrength(x,y,1) ? Math.fround(strength) : 0;
        }
        specs() { return [{mask:[this.image.handle(),this.x,this.y]}]; }
    }
    const Condition = enumType(["EQUAL","LOWER_THAN_OR_EQUAL","HIGHER_THAN_OR_EQUAL"]);
    class LayerValue {
        getClass() { return LayerValue; }
        constructor(layer,value=-1,condition=arguments.length===1 ? null : Condition.EQUAL) {
            const limit=layer.getDataSize().maxValue;
            if (arguments.length>1 && limit<0) throw new Error("Data size "+layer.getDataSize()+" not supported");
            value=Number(value)|0;
            if (arguments.length>1 && Math.abs(value)>limit) throw new Error("value "+value);
            Object.assign(this,{layer,value,condition});
            Object.freeze(this);
        }
    }
    const ObjectType=enumType(["TERRAIN","BIT_LAYER","INT_LAYER_ANY","INT_LAYER_EQUAL",
        "INT_LAYER_EQUAL_OR_HIGHER","INT_LAYER_EQUAL_OR_LOWER","BIOME","WATER","LAND","LAVA",
        "AUTO_BIOME","ANNOTATION_ANY","ANNOTATION"]);
    const gradientLabel=__gradientLabel;
    delete globalThis.__gradientLabel;
    const compileViewFilter=__viewFilter;
    delete globalThis.__viewFilter;
    function filterRoute(d) {
        if (d instanceof DimensionSnapshot) return null;
        const route=dimensionIds.get(d);
        return route?.[1].detached==null ? route : null;
    }
    // Read through the dimension's public methods. In particular a scaled
    // view may use different coordinates for discrete and continuous layers.
    function viewReader(d,x,y,layer=null) {
        return (field,name)=>{
            switch (field) {
                case "terrain": return d.getTerrainAt(x,y)?.ordinal() ?? null;
                case "height": return d.getIntHeightAt(x,y);
                case "water": return d.getWaterLevelAt(x,y);
                case "slope": return d.getSlope(x,y);
                case "autoBiome": return d.getAutoBiome(x,y);
                case "value": {
                    const l=name==="layer" ? layer : builtins.get(name);
                    return l.size==="BIT" || l.size==="BIT_PER_CHUNK"
                        ? Number(d.getBitLayerValueAt(l,x,y)) : d.getLayerValueAt(l,x,y);
                }
            }
        };
    }
    class TerrainOrLayerFilter extends Filter {
        constructor(dimension,item,prefix) {
            super();
            this.dimension=dimension;
            this.layer=this.terrain=null;
            this.value=-1;
            const step=(kind,value=null,layer=null)=>[[prefix+kind,value,layer?.index ?? null]];
            const builtin={Land:"LAND",Water:"WATER",Lava:"LAVA","Automatic Biomes":"BIOME"};
            if (terrainValues.includes(item)) {
                this.type=ObjectType.TERRAIN;
                this.terrain=item;
                this.steps=step("TerrainOrdinal",item.ordinal());
            } else if (typeof item==="string" && Object.hasOwn(builtin,item)) {
                this.type=ObjectType[builtin[item]];
                if (this.type===ObjectType.BIOME) this.value=255;
                this.steps=step(this.value===255 ? "AutoBiomes" : item);
            } else if (item instanceof Layer || item instanceof LayerValue) {
                const lv=item instanceof LayerValue;
                const layer=lv ? item.layer : item;
                const bit=layer.getDataSize().maxValue===1;
                this.inputLayer=layer;
                this.steps=step("Layer",null,layer);
                if (lv && layer===builtins.get("Biome")) {
                    this.type=item.value<0 ? ObjectType.AUTO_BIOME : ObjectType.BIOME;
                    this.value=Math.abs(item.value);
                    this.steps=step("Biome",item.value);
                } else if (lv && layer===builtins.get("Annotations")) {
                    this.type=item.condition ? ObjectType.ANNOTATION : ObjectType.ANNOTATION_ANY;
                    if (item.condition) {
                        this.value=item.value;
                        this.steps.push(["withValue",item.value,null]);
                    }
                } else {
                    if (lv && (bit || layer.getDataSize()===LayerDataSize.NONE))
                        throw new Error("Layer value of type "+layer.getClass().getSimpleName()+" not supported");
                    this.layer=layer;
                    this.type=bit ? ObjectType.BIT_LAYER : ObjectType.INT_LAYER_ANY;
                    if (lv && item.condition) {
                        this.value=item.value;
                        if (item.condition===Condition.EQUAL) {
                            this.type=ObjectType.INT_LAYER_EQUAL;
                            this.steps.push(["withValue",item.value,null]);
                        } else {
                            const higher=item.condition===Condition.HIGHER_THAN_OR_EQUAL;
                            this.type=higher ? ObjectType.INT_LAYER_EQUAL_OR_HIGHER : ObjectType.INT_LAYER_EQUAL_OR_LOWER;
                            this.steps=step(higher ? "Higher" : "Lower",item.value,layer);
                        }
                    }
                }
            } else throw new Error("Don't know how to filter on "+item);
        }
        static create(dimension,item) {
            return Array.isArray(item) ? new CombinedFilter(item.map(v=>this.create(dimension,v))) : new this(dimension,item);
        }
        getDimension() { return this.dimension; }
        getObjectType() { return this.type; }
        getTerrain() { return this.terrain; }
        getLayer() { return this.layer; }
        getValue() { return this.value; }
        toString() {
            switch (this.type) {
                case ObjectType.BIOME: return "biome "+this.value;
                case ObjectType.AUTO_BIOME: return "auto biome "+this.value;
                case ObjectType.BIT_LAYER:
                case ObjectType.INT_LAYER_ANY: return "layer "+this.layer.getName().toLowerCase();
                case ObjectType.INT_LAYER_EQUAL: return "layer "+this.layer+" is "+this.value;
                case ObjectType.INT_LAYER_EQUAL_OR_HIGHER: return "layer "+this.layer+" >= "+this.value;
                case ObjectType.INT_LAYER_EQUAL_OR_LOWER: return "layer "+this.layer+" <= "+this.value;
                case ObjectType.TERRAIN: return "terrain "+this.terrain.name().toLowerCase();
                case ObjectType.ANNOTATION_ANY: return "annotations";
                case ObjectType.ANNOTATION: return annotations.getColourName(this.value).toLowerCase()+" annotations";
                default: return this.type.name().toLowerCase();
            }
        }
        specs() {
            const dimension=filterRoute(this.dimension);
            return dimension ? [{steps:this.steps,dimension}] : null;
        }
        modifyStrength(x,y,strength) {
            const layer=this.inputLayer;
            const kind=layer===builtins.get("Biome") ? "Biome" :
                layer===builtins.get("Annotations") ? "Annotations" : layer?.size ?? "";
            this.evaluate??=compileViewFilter(JSON.stringify(this.steps),kind);
            // Standalone selectors pass through the original strength on a match.
            return this.evaluate(viewReader(this.dimension,x|0,y|0,layer),1) ? Math.fround(strength) : 0;
        }
    }
    Object.assign(TerrainOrLayerFilter,{LAND:"Land",WATER:"Water",LAVA:"Lava",AUTO_BIOMES:"Automatic Biomes",ObjectType});
    class OnlyOnTerrainOrLayerFilter extends TerrainOrLayerFilter {
        constructor(d,item) { super(d,item,"onlyOn"); }
    }
    class ExceptOnTerrainOrLayerFilter extends TerrainOrLayerFilter {
        constructor(d,item) { super(d,item,"exceptOn"); }
    }
    class FilterBuilder {
        getClass() { return FilterBuilder; }
        // Builder's Java int fields default to zero, unlike CreateFilterOp.
        constructor(d) { this.args=[d,false,false,0,0,false,false,null,false,null,0,false]; }
        inSelection() { this.args[1]=true; return this; }
        outsideSelection() { this.args[2]=true; return this; }
        aboveLevel(n) { this.args[3]=n; return this; }
        belowLevel(n) { this.args[4]=n; return this; }
        betweenLevels(a,b) { return this.aboveLevel(a).belowLevel(b); }
        feather() { this.args[5]=true; return this; }
        onlyOn(v) { this.args[6]=v!=null; this.args[7]=v; return this; }
        exceptOn(v) { this.args[8]=v!=null; this.args[9]=v; return this; }
        slopeIsAbove(n) { this.args[10]=n; this.args[11]=true; return this; }
        slopeIsBelow(n) { this.args[10]=n; this.args[11]=false; return this; }
        build() { return new DefaultFilter(...this.args); }
    }
    class DefaultFilter extends Filter {
        static buildForDimension(d) { return new FilterBuilder(d); }
        constructor(d,inside,outside,above,below,feather,only,on,except,off,degrees,higher) {
            super();
            this.targets=[];
            if (inside && outside) throw new Error("inSelection and outsideSelection are mutually exclusive");
            this.dimension=d;
            this.layers={};
            this.steps=[];
            if ((above|0)!==-2147483648) this.steps.push(["aboveLevel",above|0,null]);
            if ((below|0)!==-2147483648) this.steps.push(["belowLevel",below|0,null]);
            if (inside || outside) this.steps.push([inside ? "inSelection" : "outsideSelection",null,null]);
            if (feather) this.steps.push(["feather",null,null]);
            if ((degrees|0)>=0) this.steps.push([higher ? "slopeIsAbove" : "slopeIsBelow",degrees|0,null]);
            this.only=only;
            this.except=except;
            this.onlyFilter=on==null ? null : OnlyOnTerrainOrLayerFilter.create(d,on);
            this.exceptFilter=off==null ? null : ExceptOnTerrainOrLayerFilter.create(d,off);
            this.layers.onlyOn=this.onlyFilter?.getLayer?.();
            this.layers.exceptOn=this.exceptFilter?.getLayer?.();
            if (except) this.targets.push(this.exceptFilter);
            if (only) this.targets.push(this.onlyFilter);
        }
        getAboveLevel() { return this.steps.findLast(s => s[0] === "aboveLevel")?.[1] ?? -2147483648; }
        getBelowLevel() { return this.steps.findLast(s => s[0] === "belowLevel")?.[1] ?? -2147483648; }
        isInSelection() { return this.steps.some(s => s[0] === "inSelection"); }
        getOnlyOnLayer() { return this.layers.onlyOn ?? null; }
        getExceptOnLayer() { return this.layers.exceptOn ?? null; }
        setDimension(d) {
            this.dimension=d;
            for (const target of [this.onlyFilter,this.exceptFilter]) if (target instanceof TerrainOrLayerFilter) target.dimension=d;
        }
        getDimension() { return this.dimension; }
        toString() {
            const parts=[];
            let target=this.isInSelection() ? "in selection" :
                this.steps.some(s=>s[0]==="outsideSelection") ? "outside selection" : "";
            if (this.only) target+=(target ? " and " : "")+"only on "+this.onlyFilter;
            if (this.except) target+=(target ? " " : "")+"except on "+this.exceptFilter;
            if (target) parts.push(target);
            const above=this.getAboveLevel(),below=this.getBelowLevel(),none=-2147483648;
            if (above!==none && below!==none)
                parts.push("height "+(above>below ? "not " : "")+"between "+above+" and "+below);
            else if (above!==none) parts.push("height at or above "+above);
            else if (below!==none) parts.push("height at or below "+below);
            const gradient=this.steps.find(s=>s[0]==="slopeIsAbove" || s[0]==="slopeIsBelow");
            if (gradient) parts.push("gradient "+(gradient[0]==="slopeIsAbove" ? "above " : "below ")+gradientLabel(gradient[1]));
            return "DefaultFilter{"+parts.join(" and ")+"}";
        }
        specs() {
            const dimension=filterRoute(this.dimension);
            if (!dimension) return null;
            if (this.targets.every(t=>t instanceof TerrainOrLayerFilter))
                return [{steps:[...this.targets.flatMap(t=>t.steps),...this.steps],dimension}];
            const selectors=[];
            for (const target of this.targets) {
                const specs=target?.specs();
                if (!specs) return null;
                selectors.push(...specs);
            }
            const [selection,rest]=this.splitSteps();
            return [{steps:selection,dimension},...selectors,{steps:rest,dimension}];
        }
        splitSteps() {
            const selection=s=>s[0]==="inSelection" || s[0]==="outsideSelection";
            return [this.steps.filter(selection),this.steps.filter(s=>!selection(s))];
        }
        modifyStrength(x,y,strength) {
            strength=Math.fround(strength);
            if (!(strength>0)) return 0;
            const read=viewReader(this.dimension,x|0,y|0);
            if (!this.viewRules) {
                this.viewRules=this.splitSteps().map(steps=>steps.length ? compileViewFilter(JSON.stringify(steps),"") : null);
            }
            const [selection,rest]=this.viewRules;
            if (selection && !selection(read,strength)) return 0;
            for (const target of this.targets) if (target.modifyStrength(x,y,strength)<=0) return 0;
            return rest ? rest(read,strength) : strength;
        }
    }
    const LevelType=enumType(["BETWEEN","OUTSIDE","ABOVE","BELOW"]);
    Object.assign(DefaultFilter,{Condition,LevelType,LayerValue,Builder:FilterBuilder});
    function createFilter() {
        // CreateFilterOp stores actual selectors. In particular withValue
        // replaces the selected Layer with a LayerValue at call time.
        const items={onlyOn:null,exceptOn:null};
        let last="onlyOn", above=-2147483648, below=-2147483648, degrees=-1;
        let inside=false, outside=false, feather=false, higher=false;
        const builder=operation("createFilter",[],()=>new DefaultFilter(null,inside,outside,above,below,
            feather,items.onlyOn!=null,items.onlyOn,items.exceptOn!=null,items.exceptOn,degrees,higher));
        function method(name,fn) {
            builder[name]=value=>{ fn(value); return builder; };
        }
        method("aboveLevel",n=>above=n|0);
        method("belowLevel",n=>below=n|0);
        method("feather",()=>feather=true);
        for (const aboveSlope of [true,false]) {
            method(aboveSlope ? "aboveDegrees" : "belowDegrees",n=>{
                n|=0;
                if (n<0 || n>90) throw new ScriptException("Degrees must be between 0 and 90 (inclusive)");
                if (degrees!==-1) throw new ScriptException("aboveDegrees and belowDegrees may not both be specified");
                degrees=n;
                higher=aboveSlope;
            });
        }
        function selection(within) {
            if (within ? outside : inside)
                throw new ScriptException("inSelection and outsideSelection may not both be specified");
            inside=within;
            outside=!within;
        }
        method("inSelection",()=>selection(true));
        method("outsideSelection",()=>selection(false));
        const selectors={
            Terrain:n=>Terrain.VALUES[terrainIndex(n|0)],
            Layer:layer=>layer,
            Biome:n=>new LayerValue(builtins.get("Biome"),n|0),
            AutoBiome:n=>new LayerValue(builtins.get("Biome"),-(n|0)),
            AutoBiomes:()=>TerrainOrLayerFilter.AUTO_BIOMES,
            Water:()=>TerrainOrLayerFilter.WATER,
            Land:()=>TerrainOrLayerFilter.LAND
        };
        for (const prefix of Object.keys(items)) for (const [kind,select] of Object.entries(selectors)) {
            method(prefix+kind,value=>{
                if (items[prefix]!=null) throw new ScriptException(prefix==="onlyOn"
                    ? 'Only one "only on" or condition may be specified'
                    : 'Only one or "except on" condition may be specified');
                items[prefix]=select(value);
                last=prefix;
            });
        }
        const label=()=>last==="onlyOn" ? '"only on"' : '"except on"';
        method("withValue",value=>{
            const layer=items[last];
            if (!(layer instanceof Layer)) throw new ScriptException('No '+label()+' layer selected for "with value", or more than one "with value" specified');
            if (![LayerDataSize.NIBBLE,LayerDataSize.BYTE].includes(layer.getDataSize()))
                throw new ScriptException("A value may only be specified for continuous or discrete layer types");
            items[last]=new LayerValue(layer,value|0);
        });
        for (const [name,qualifier] of [["orHigher","or higher"],["orLower","or lower"]]) method(name,()=>{
            const item=items[last];
            if (item==null || item instanceof Layer)
                throw new ScriptException("No "+label()+" layer "+(item==null?"":"value ")+'specified for "'+qualifier+'"');
            if (!(item instanceof LayerValue)) throw new TypeError("Expected a layer value");
            // CreateFilterOp always uses LayerValue(layer, value), which sets Condition.EQUAL.
            throw new ScriptException('Only one of "or lower" and "or higher" may be specified for '+label()+' value');
        });
        return builder;
    }
    function mapping(operationName, source) {
        const req = {mode: "set", dimension: 0, filters: [], ranges: [], colours: [], shift: [0, 0], scale: 100};
        if (source == null) throw new ScriptException((operationName==="applyLayer" ? "layer" : "heightMap")+" may not be null");
        let filter, destination, outputLayer=null;
        if (operationName === "applyLayer") {
            outputLayer=source;
            req.layer = source.index;
            req.value = {BIT:1, BIT_PER_CHUNK:1, NIBBLE:8, BYTE:128}[source.getDataSize()];
            if (req.value == null) throw new ScriptException("Layer type "+source.getClass().getSimpleName()+" not supported");
        }
        if (operationName === "applyTerrain") {
            req.mode = "terrain";
            const index=Number(source)|0;
            if (index<0 || index>=Terrain.VALUES.length) throw new ScriptException("Invalid terrain index specified");
            req.terrain=index;
        }
        const builder = operation(operationName, [], () => {
            if (req.mode!=="terrain" && !outputLayer) throw new ScriptException("layer not specified");
            if (!destination) throw new ScriptException("world not specified");
            req.layerName=outputLayer?.getName();
            call("validateMapping",req,operationName==="applyHeightMap",outputLayer?.size);
            const dimension=destination.getDimension(req.dimension);
            if (!dimension) throw new ScriptException("Non existent dimension specified");
            const map=operationName!=="applyHeightMap" ? null :
                source instanceof heightMaps.AbstractHeightMap ? source : new heightMaps.AbstractHeightMap(source);
            // A reused builder can alternate between bulk and live execution.
            // Keep the source handle and callback state local to this go().
            return dimensionMappings.get(dimension)({...req},outputLayer,filter,map);
        });
        const next = fn => (...args) => { fn(...args); return builder; };
        builder.toWorld = next(world => { destination = world; req.world = worlds.get(world); });
        builder.applyToLayer = next(layer => {
            outputLayer=layer;
            req.layer = layer?.index ?? null;
            if (req.mode === "terrain") req.mode = "set";
        });
        builder.applyToTerrain = next(() => { outputLayer=null; req.layer = null; req.mode = "terrain"; });
        ["Surface", "Nether", "End"].forEach((key, i) => {
            builder["applyTo" + key] = next(() => { req.dimension = i; });
            builder["applyTo" + key + "Ceiling"] = next(() => { req.dimension = ~i; });
        });
        builder.setAlways = next(() => { req.mode = "set"; });
        builder.setWhenHigher = next(() => { req.mode = "higher"; });
        builder.setWhenLower = next(() => { req.mode = "lower"; });
        builder.shift = next((x,y) => { req.shift = [Number(x)|0, Number(y)|0]; });
        builder.scale = next(n => { req.scale = Number(n)|0; });
        builder.withFilter = next(value => { filter = asFilter(value); });
        let lo = 0, hi = 0, colour = null;
        builder.fromLevel = builder.fromLevels = next((a,b = a) => {
            if (req.colours.length) throw new ScriptException("Cannot mix grey scale and colour mapping");
            lo = Number(a)|0;
            hi = Number(b)|0;
        });
        builder.fromColour = next((...channels) => {
            if (channels.length === 3) channels.unshift(255);
            if (channels.length !== 4) throw new TypeError("Expected RGB or ARGB");
            const names=["alpha","red","green","blue"];
            colour = channels.reduce((packed, n, i) => {
                n=Number(n)|0;
                if (n<0 || n>255) throw new ScriptException("Invalid "+names[i]+" value "+n+" specified");
                return packed*256+n;
            },0);
        });
        function range(start,end) {
            // MappingOp writes its int[65536] immediately. A caught exception
            // leaves the in-bounds prefix mapped with the original slope.
            if (lo>hi) return;
            if (lo>=0 && lo<=65535) req.ranges.push([lo,hi,start,end]);
            if (lo<0 || hi>65535)
                throw new RangeError("Index "+(lo<0 || lo>65535 ? lo : 65536)+" out of bounds for length 65536");
        }
        function assign(value) {
            if (colour == null) range(value,value);
            else {
                req.colours.push([colour,value]);
                colour = null;
            }
        }
        builder.toLevel = next(n => {
            n=Number(n)|0;
            if (n<0 || n>255) throw new ScriptException("Illegal value for layer: " + n);
            assign(n);
            req.value=n;
        });
        builder.toTerrain = next(n => {
            n=Number(n)|0;
            if (n<0 || n>=Terrain.VALUES.length) throw new ScriptException("Illegal value for terrain index: "+n);
            assign(n);
        });
        builder.toLevels = next((a,b) => {
            a=Number(a)|0;
            b=Number(b)|0;
            if (colour != null) throw new RangeError("Cannot map a colour to a range");
            if (lo === hi && a!==b) throw new RangeError("Cannot map a single value to a range");
            range(a,b);
        });
        return builder;
    }
    const commands = {
        createFilter,
        applyHeightMap: map => mapping("applyHeightMap", map),
        applyLayer: layer => mapping("applyLayer", layer),
        applyTerrain: terrain => mapping("applyTerrain", terrain),
        getLayer: () => operation("getLayer", ["fromFile","withName","fromWorld"], o => {
            if (o.fromFile!=null) return wrapLayer(call("getLayer",null,o.fromFile));
            const name=o.withName;
            if (!name) throw new ScriptException("name not set");
            if (o.fromWorld!=null) {
                for (const dimension of o.fromWorld.getDimensions())
                    for (const layer of dimension.getAllLayers(false))
                        if (layer.getName()===name) return layer;
                throw new ScriptException('World contains no layer named "'+name+'"');
            }
            if (name==="Biomes") return builtins.get("Biome");
            if (name==="Annotations" || name==="Populate") return builtins.get(name);
            const layer=layerManager.getLayer(name);
            if (!layer) throw new ScriptException('No default layer named "'+name+'" exists and no world specified');
            return layer;
        }),
        getTerrain: () => operation("getTerrain", ["fromFile"], o => mixedMaterial(call("getTerrain",o.fromFile))),
        installCustomTerrain(terrain) {
            if (terrain == null) throw new ScriptException("terrain may not be null");
            return operation("installCustomTerrain", ["inSlot","toWorld"], o => {
                const world=o.toWorld, materials=worldMaterials.get(world);
                if (!materials) throw new ScriptException("world not set");
                const slot=Number(o.inSlot ?? 0)|0;
                const index=slot>0 ? slot-1 : materials.indexOf(null);
                if (index<0) throw new ScriptException("No free custom terrain slots");
                world.setMixedMaterial(index,terrain);
                return Terrain.VALUES.indexOf(Terrain.getCustomTerrain(index));
            });
        },
        getBiomeId: () => operation("getBiomeId", ["fromWorld","withName"], o => {
            worldBiomeSync.get(o.fromWorld)?.();
            return call("biomeId",worlds.get(o.fromWorld),o.withName);
        }),
        mergeWorld: () => operation("mergeWorld", [], () => {
            throw new ScriptException("WorldPainter MergeWorldOp has no implemented merge operation");
        }),
        getMapFormat: () => operation("getMapFormat", ["withId", "withName"], ({withId, withName}) => {
            if (withId != null && withName != null) throw new ScriptException("Both name and id set");
            if (withId == null && withName == null) throw new ScriptException("name or id not set");
            const platform = withId != null ? Platform.getById(withId) : platforms.find(p => p.displayName.toLowerCase() === withName.toLowerCase());
            if (!platform) throw new ScriptException('There is no map format with '+(withId!=null ? 'ID' : 'name')+' "'+(withId ?? withName)+'"');
            return platform;
        }),
        getWorld: () => operation("getWorld", ["fromFile"], ({fromFile}) => {
            let info;
            try { info=call("getWorld",fromFile); }
            catch (error) { throw new ScriptException("I/O error while loading world "+fromFile,projectIO.ioError(error)); }
            if (!info.failure) return wrapWorld(info);
            try { return projectIO.readProject(info); }
            catch (cause) {
                const message=cause instanceof projectIO.UnloadableWorldException
                    ? "Unloadable world "+fromFile+" (not a WorldPainter world?)"
                    : "I/O error while loading world "+fromFile;
                throw new ScriptException(message,cause);
            }
        }),
        saveWorld(world) {
            if (!worlds.has(world)) throw new ScriptException("world may not be null");
            return operation("saveWorld", ["toFile"], o => {
                if (o.toFile == null) throw new ScriptException("Missing project filename");
                syncWorld(world);
                call("saveWorld", worlds.get(world), o.toFile, savedHistory(world),customMaterials,Math.max(0,Configuration.getInstance().getWorldFileBackups()));
                return null;
            });
        },
        exportWorld(world) {
            if (!worlds.has(world)) throw new ScriptException("world may not be null");
            const dir = call("defaultExportDirectory");
            return operation("exportWorld", ["toDirectory"], o => {
                // ExportWorldOp also refreshes Terrain's static registry for subsequent script operations.
                for (let i=0; i<customMaterials.length; i++) Terrain.setCustomMaterial(i,world.getMixedMaterial(i));
                return exportWorldOperation(world,String(o.toDirectory ?? dir));
            });
        },
        createWorld() {
            let image;
            const opts = {platform:Configuration.getInstance().getDefaultPlatform()?.id};
            const builder = operation("createWorld", [], () => {
                if (!image) throw new ScriptException("heightMap not set");
                const name = image.getName().replace(/\.[^.]*$/, "");
                const configuration=Configuration.getInstance();
                const world=wrapWorld(call("createWorld",image.nativeId(),name,
                    {...opts,imageFile:image.file,defaults:configuration.defaults},configuration.index,
                    configuration.theme===undefined ? null : configuration.theme ? themes.forImport(configuration.theme) : false));
                if (configuration.theme) {
                    const d=world.getDimension(0);
                    d.getTileFactory().setTheme(configuration.theme);
                }
                world.getDimension(0).setGenerator(configuration.getDefaultGenerator());
                configuration.applyImportSettings(world.getDimension(0));
                return world;
            });
            builder.fromHeightMap = value => {
                if (value!=null && !(value instanceof heightMaps.BitmapHeightMap)) throw new TypeError("Expected BitmapHeightMap");
                image = value;
                return builder;
            };
            builder.withMapFormat = format => { opts.platform = format.id; return builder; };
            for (const key of ["scale", "withWaterLevel", "withLowerBuildLimit", "withUpperBuildLimit"]) {
                builder[key] = value => { opts[key] = Number(value) | 0; return builder; };
            }
            for (const key of ["shift", "fromLevels", "toLevels"]) {
                builder[key] = (a, b) => {
                    if (key !== "shift" && opts[key]) throw new ScriptException("Only one mapped range supported, for now");
                    opts[key] = [Number(a) | 0, Number(b) | 0];
                    return builder;
                };
            }
            return builder;
        },
        getHeightMap() {
            let channel;
            const builder = operation("getHeightMap", ["fromFile"], o => {
                let bitmap;
                try { bitmap=loadBitmap(o.fromFile); }
                catch (cause) { throw new ScriptException("I/O error while loading image "+o.fromFile,cause); }
                if (bitmap==null) throw new TypeError("ImageIO.read returned null for "+o.fromFile);
                // GetHeightMapOp checks the BufferedImage type. The selected
                // band belongs to the height map, never the underlying image.
                const map=heightMaps.BitmapHeightMap.fromFile(bitmap,channel);
                const type=map.getImage().getType();
                if (channel!=null && (type===BufferedImage.TYPE_BYTE_BINARY || type===BufferedImage.TYPE_BYTE_GRAY))
                    throw new ScriptException("Colour channel selected for grey scale image");
                return map;
            });
            ["Red","Green","Blue"].forEach((color, i) => {
                builder["select" + color + "Channel"] = function() { channel = i; return builder; };
            });
            return builder;
        },
    };
    const {types:scriptTypes,ScriptException,ScriptingContext}=__scriptingBindings(commands,Layer,enumType,__version);
    delete globalThis.__scriptingBindings;
    globalThis.wp=new ScriptingContext(true);
    // Java strings exposed to Nashorn keep their Java equality operation.
    // Keep ordinary script strings primitive for strict comparisons and JSON.
    Object.defineProperty(String.prototype,"equals",{
        configurable:true,writable:true,
        value(other) { return (typeof other==="string" || other instanceof String) && String(this)===String(other); }
    });
    const {Path,File,pathKey}=__pathBindings(call,__fileSeparator);
    delete globalThis.__pathBindings;
    delete globalThis.__fileSeparator;
    const Paths={get:Path.of};
    const Files={
        readString:path=>call("readString",String(path)),
        createFile(path,...attrs) {
            if (attrs.flat().length) throw new Error("Unsupported initial file attributes");
            call("createFile",String(path));
            return path;
        },
        exists:path=>call("exists",String(path)||"."),
        isDirectory:path=>call("isDirectory",String(path)||"."),
        isRegularFile:path=>call("isFile",String(path))
    };
    const inputs=__inputBindings(call,File,Files);
    delete globalThis.__inputBindings;
    globalThis.load = function load(source) {
        if (source instanceof File) return __loadScript(source.getName(),source.getPath(),null);
        if (typeof source === "string") return __loadScript(source,source,null);
        if (source && typeof source === "object" && "name" in source && "script" in source)
            return __loadScript(String(source.name),null,String(source.script));
        throw new TypeError("Cannot load script " + source);
    };
    let activeConfiguration;
    class Configuration {
        constructor(file=null) {
            const {index,defaults,generator,maxThreadCount=null}=call("config",file==null ? null : String(file));
            this.maxThreadCount=maxThreadCount;
            this.generator=generators.restore(generator);
            this.index=index;
            this.defaults=defaults;
            this.terrainSettings={
                getSubsurfaceMaterial:()=>Terrain.valueOf(defaults.subsurfaceMaterial),
                setSubsurfaceMaterial:terrain=>{ defaults.subsurfaceMaterial=terrain.name(); }
            };
            // Decode saved exporter settings on first access. Keep the
            // script objects alive so later imports see edits to a setting.
            let saved;
            const load=()=>{
                if (saved) return saved;
                const data=index==null?{}:call("configLayerSettings",index,Array.from(settingTypes.keys()));
                saved=new HashMap();
                for (const [name,values] of Object.entries(data)) {
                    const {layer,type}=settingTypes.get(name);
                    saved.set(layer,Object.assign(Object.create(type.prototype),
                        {layerName:name,data:values,owners:new Set()}));
                }
                return saved;
            };
            this.terrainSettings.getLayerSettings=layer=>load().get(layer) ?? null;
            this.terrainSettings.getAllLayerSettings=()=>fixedMap(...Array.from(load()).flat());
            this.terrainSettings.setLayerSettings=(layer,settings)=>{
                if (settings!=null && (!(settings instanceof ExporterSettings) || settings.getLayer()!==layer))
                    throw new Error("Settings do not match "+layer.getName());
                const entries=load();
                if (settings==null) entries.delete(layer);
                else entries.set(layer,settings);
                this.editedLayers ??= new Set();
                this.editedLayers.add(layer);
            };
            this.applyImportSettings=d=>{
                // Unopened settings already travelled with the native stream.
                if (!saved) return;
                for (const layer of this.editedLayers ?? []) {
                    if (!saved.has(layer)) d.setLayerSettings(layer,null);
                }
                for (const [layer,settings] of saved) {
                    const copy=settings.clone();
                    if (layer===builtins.get("Resources")) copy.setMinimumLevel(this.getDefaultResourcesMinimumLevel());
                    d.setLayerSettings(layer,copy);
                }
            };
            dimensionEnums(this.terrainSettings,key=>defaults[key],(key,value)=>{defaults[key]=value;},false);
            for (const key of ["topLayerMinDepth","topLayerVariation","bottomless","populate","borderSize"])
                configField(this.terrainSettings,defaults,key,"");
            for (const key of ["maxHeight","allowCheats","createGoodiesChest","mapFeatures","resourcesMinimumLevel",
                    "gridSize","gridEnabled","contourSeparation","contoursEnabled"])
                configField(this,defaults,key,"Default");
            configField(this,defaults,"worldFileBackups","");
        }
        getMaxThreadCount() { return this.maxThreadCount; }
        setMaxThreadCount(value) { this.maxThreadCount=value==null ? null : Number(value)|0; }
        getAdvancedSetting(key) {
            const value=System.getProperty(Configuration.ADVANCED_SETTING_PREFIX+"."+key.key);
            return value==null ? key.defaultValue : key.toValue(value);
        }
        static paths() {
            return call("configPaths",__version.endsWith("-SNAPSHOT"),
                System.getProperty("org.pepsoft.worldpainter.classifier"),System.getProperty("user.home"));
        }
        static getConfigDir() {
            const paths=Configuration.paths();
            return paths ? new File(paths[0]) : null;
        }
        static getConfigFile() {
            const dir=Configuration.getConfigDir();
            return dir && new File(dir,"config");
        }
        static load(file) {
            if (arguments.length===0) {
                const path=Configuration.paths()?.[1];
                return path ? new Configuration(path) : null;
            }
            return new Configuration(file);
        }
        static getInstance() { return activeConfiguration; }
        static setInstance(value) { activeConfiguration=value; }
        getHeightMapDefaultTheme() {
            if (this.theme===undefined) this.theme=this.index==null?null:themes.fromConfiguration(call("configTheme",this.index));
            return this.theme;
        }
        setHeightMapDefaultTheme(theme) {
            if (theme!=null && !(theme instanceof themes.Theme)) throw new TypeError("Expected a Theme");
            this.theme=theme ?? null;
        }
        getDefaultGenerator() { return this.generator; }
        setDefaultGenerator(value) { this.generator=value; }
        getDefaultGameType() { return GameType.valueOf(this.defaults.gameType); }
        setDefaultGameType(mode) { this.defaults.gameType=GameType.valueOf(mode).name(); }
        getDefaultPlatform() { return Platform.getById(this.defaults.platform); }
        setDefaultPlatform(platform) { this.defaults.platform=platform.id; }
        getDefaultTerrainAndLayerSettings() { return this.terrainSettings; }
    }
    function configField(target,data,key,prefix) {
        const suffix=prefix+key[0].toUpperCase()+key.slice(1);
        const flag=typeof data[key]==="boolean";
        target[(flag?"is":"get")+suffix]=()=>data[key];
        target["set"+suffix]=value=>{data[key]=flag ? Boolean(value) : Number(value)|0;};
    }
    let systemProperties;
    function propertyName(key) {
        if (key==null) throw new TypeError("NullPointerException");
        if (String(key)==="") throw new Error("IllegalArgumentException: empty property key");
        return String(key);
    }
    const nanoTime=globalThis.__nanoTime;
    delete globalThis.__nanoTime;
    const System = {
        nanoTime:()=>BigInt(nanoTime()),
        exit,
        getenv: key => call("getenv", key), gc: () => __gc(),
        getProperties() { return systemProperties ??= new Properties(Object.entries(call("systemProperties"))); },
        setProperties(value) { systemProperties=value; },
        getProperty(key,fallback=null) { return System.getProperties().getProperty(propertyName(key),fallback); },
        setProperty(key,value) {
            if (value==null) throw new TypeError("NullPointerException");
            return System.getProperties().setProperty(propertyName(key),value);
        },
        clearProperty(key) { return System.getProperties().remove(propertyName(key)); },
        lineSeparator:()=>System.getProperty("line.separator")
    };
    class Color {
        constructor(r,g,b,a=255) {
            this.rgb = b == null ? r & 0xffffff : (r << 16) | (g << 8) | b;
            this.alpha = b == null && g === true ? r >>> 24 : a;
        }
        getRGB() { return (this.alpha<<24) | this.rgb; }
        getRed() { return this.rgb>>16&255; }
        getGreen() { return this.rgb>>8&255; }
        getBlue() { return this.rgb&255; }
        getAlpha() { return this.alpha; }
    }
    for (const [name,rgb] of Object.entries({white:0xffffff,lightGray:0xc0c0c0,gray:0x808080,darkGray:0x404040,
        black:0,red:0xff0000,pink:0xffafaf,orange:0xffc800,yellow:0xffff00,green:0x00ff00,
        magenta:0xff00ff,cyan:0x00ffff,blue:0x0000ff})) {
        Color[name] = Color[name.replace(/Gray$/,"_Gray").toUpperCase()] = new Color(rgb);
    }
    class NoiseSettings {
        constructor(seed=0,range=0,roughness=0,scale=1) {
            this.seed = BigInt(seed);
            this.range = Number(range)|0;
            this.roughness = Number(roughness)|0;
            this.scale = Math.fround(scale);
            this.listeners = new Map();
        }
        static from(n) {
            if (n == null || n instanceof NoiseSettings) return n ?? null;
            return new NoiseSettings(n.seed,n.range,n.roughness,n.scale);
        }
        toJSON() { return {seed:String(this.seed),range:this.range,roughness:this.roughness,scale:this.scale}; }
        clone() { return new NoiseSettings(this.seed,this.range,this.roughness,this.scale); }
        equals(n) {
            return n instanceof NoiseSettings && n.range === this.range &&
                n.roughness === this.roughness && Object.is(n.scale,this.scale);
        }
    }
    for (const [name,cast] of Object.entries({Seed:BigInt,Range:n=>n|0,Roughness:n=>n|0,Scale:Math.fround})) {
        const key = name.toLowerCase();
        NoiseSettings.prototype["get"+name] = function() { return this[key]; };
        NoiseSettings.prototype["set"+name] = function(value) {
            this[key] = cast(value);
            for (const notify of this.listeners.values()) notify(this);
        };
    }
    const materialCache = new Map(), numberedMaterials = new Map();
    function parseProperties(text) {
        return text ? Object.fromEntries(text.split(",").map(p => p.split("="))) : {};
    }
    function stateMaterial(state) {
        const [name,props] = state.split("[");
        return Material.get(name.includes(":") ? name : "minecraft:"+name,parseProperties(props?.slice(0,-1)));
    }
    const Direction = Object.freeze({
        ...enumType(["NORTH","EAST","SOUTH","WEST"],(name,i)=>({
            toString:()=>name.toLowerCase(),
            rotate:steps=>Direction.values()[(i+Number(steps))&3],
            mirror(axis) { return ((i^axis.ordinal())&1) ? this.opposite() : this; },
            opposite() { return this.rotate(2); },
            left() { return this.rotate(-1); },
            right() { return this.rotate(1); },
            getDx:()=>[0,1,0,-1][i],
            getDy:()=>[-1,0,1,0][i]
        })),
        get class() { return this; },
        parse:str=>Direction.valueOf(String(str).toUpperCase())
    });
    const halfPi = Math.fround(Math.PI/2), twoPi = Math.fround(Math.PI*2);
    class CoordinateTransform {
        constructor(turns=0,scale=1,dx=0,dy=0) {
            Object.assign(this,{turns,scale,dx,dy});
            Object.freeze(this);
        }
        static getScalingInstance(scale) {
            scale = Math.fround(scale);
            return scale===1 ? this.NOOP : new CoordinateTransform(0,scale);
        }
        isScaling() { return this.scale!==1; }
        isRotating() { return this.turns!==0; }
        getScale() { return this.scale; }
        transformInPlace(p) {
            const x=p.x|0, y=p.y|0;
            if (this.isScaling()) {
                const round = n=>Math.max(-2147483648,Math.min(2147483647,Math.round(Math.fround(n*this.scale))))|0;
                p.x=round(x); p.y=round(y);
            } else switch (this.turns) {
                case 1: p.x=~y; p.y=x; break;
                case 2: p.x=~x; p.y=~y; break;
                case 3: p.x=y; p.y=~x; break;
                default: p.x=(x+this.dx)|0; p.y=(y+this.dy)|0;
            }
        }
        transform(x,y,z) {
            if (x instanceof heightMaps.Rectangle) {
                if (this===CoordinateTransform.NOOP) return x;
                const a=this.transform(x.x,x.y), b=this.transform(x.x+x.width-1,x.y+x.height-1);
                return new heightMaps.Rectangle(Math.min(a.x,b.x),Math.min(a.y,b.y),
                    Math.abs((a.x-b.x)|0)+1,Math.abs((a.y-b.y)|0)+1);
            }
            if (x instanceof heightMaps.AbstractHeightMap) {
                if (this===CoordinateTransform.NOOP) return x;
                if (this.isScaling()) return x.scaled(this.scale);
                const builder=heightMaps.TransformingHeightMap.build().withHeightMap(x).withName(x.getName());
                return (this.isRotating() ? builder.withRotation(Math.fround(halfPi*this.turns)) :
                    builder.withOffset(this.dx,this.dy)).now();
            }
            if (x instanceof Point || x instanceof Point3i) return this.transform(x.x,x.y,x.z);
            if (typeof x?.ordinal==="function") return x.rotate(this.turns);
            const point = z===undefined ? new Point(x,y) : new Point3i(x,y,z|0);
            this.transformInPlace(point);
            return point;
        }
        inverseTransform(direction) { return direction.rotate(-this.turns); }
        transformScalar(value) { return Math.fround(Math.fround(value)*this.scale); }
        transformAngle(angle) {
            angle=Math.fround(angle);
            if (!this.turns) return angle;
            const delta=[0,-halfPi,2*halfPi,halfPi][this.turns];
            angle=Math.fround(angle+delta);
            // Each step in CoordinateTransform is a Java float operation.
            const step=this.turns===1 ? twoPi : -twoPi;
            while (this.turns===1 ? angle<0 : angle>=twoPi) {
                const next=Math.fround(angle+step);
                if (next===angle) break;
                angle=next;
            }
            return angle;
        }
    }
    CoordinateTransform.NOOP=new CoordinateTransform();
    CoordinateTransform.ROTATE_CLOCKWISE_90_DEGREES=new CoordinateTransform(1);
    CoordinateTransform.ROTATE_180_DEGREES=new CoordinateTransform(2);
    CoordinateTransform.ROTATE_CLOCKWISE_270_DEGREES=new CoordinateTransform(3);
    class Translation extends CoordinateTransform {
        constructor(dx,dy) {
            dx|=0; dy|=0;
            if (!dx && !dy) throw new Error("dx and dy may not both be zero");
            super(0,1,dx,dy);
        }
    }
    const orientations = new WeakMap();
    function orient(material,spec) {
        let cache = orientations.get(material);
        if (!cache) orientations.set(material,cache=new Map());
        const key = spec.platform+":"+spec.kind+":"+(spec.steps ?? spec.y);
        if (!cache.has(key)) cache.set(key,stateMaterial(call("orientMaterial",spec,material)));
        return cache.get(key);
    }
    const horizontalSchemes = new WeakMap(), invertedMaterials = new WeakMap();
    function schemes(material) {
        if (horizontalSchemes.has(material)) return horizontalSchemes.get(material);
        const override = call("horizontalScheme",material), p = material.properties;
        const result = new Set();
        if (override != null) {
            if (override!=="none") result.add(override==="facing_asym" ? "facing" : override);
        } else {
            if (["north","east","south","west"].every(k=>Object.hasOwn(p,k))) result.add("cardinal_directions");
            if (["x","y","z"].includes(p.axis)) result.add("axis");
            if (["north","east","south","west"].includes(p.facing)) result.add("facing");
            if (/^([0-9]|1[0-5])$/.test(p.rotation)) result.add("rotation");
            if (/^(east_west|north_south|(north|south)_(east|west)|ascending_(north|east|south|west)|(inner|outer)_(left|right))$/.test(p.shape)) result.add("shape");
            if (["left","right"].includes(p.type)) result.add("type");
            if (["left","right"].includes(p.hinge)) result.add("hinge");
        }
        horizontalSchemes.set(material,result);
        return result;
    }
    class Material {
        getDirection() {
            const active = schemes(this);
            if (active.has("axis")) {
                if (this.properties.axis==="x") return Direction.EAST;
                if (this.properties.axis==="z") return Direction.SOUTH;
            }
            return active.has("facing") ? Direction.parse(this.properties.facing) : null;
        }
        setDirection(direction) {
            const active = schemes(this);
            if (!active.size) throw new Error("Block type "+this.blockType+" has no direction");
            let m = this;
            if (active.has("axis")) m=m.withProperty("axis",direction.getDx() ? "x" : "z");
            if (active.has("facing")) m=m.withProperty("facing",direction);
            if (active.has("rotation")) m=m.withProperty("rotation",[8,12,0,4][direction.ordinal()]);
            return m;
        }
        invert(platform) {
            // Java caches the first inversion on the material itself.
            if (!invertedMaterials.has(this)) {
                const target=call("invertMaterial",this,platform.id);
                invertedMaterials.set(this,target==null ? this : stateMaterial(target));
            }
            return invertedMaterials.get(this);
        }
        rotate(steps,platform) {
            steps &= 3;
            return steps ? orient(this,{kind:"rotate",steps,platform:platform.id}) : this;
        }
        mirror(axis,platform) {
            return orient(this,{kind:"mirror",y:!!(axis.ordinal()&1),platform:platform.id});
        }
        static getByCombinedIndex(index) {
            index|=0;
            if (index<0) throw new RangeError("Negative material index "+index);
            const block=index>>4, data=index&15, key=block+":"+data;
            if (!numberedMaterials.has(key)) {
                let material=stateMaterial(call("legacyMaterial",block,data));
                // Several legacy IDs can have the same modern identity.
                // Numeric lookup must still return the original numbered block.
                if (index<4096 && material.index!=null && material.index!==index) {
                    material=new Material(material.name,material.properties);
                    Object.defineProperties(material,{blockType:{value:block},data:{value:data}});
                }
                numberedMaterials.set(key,material);
            }
            return numberedMaterials.get(key);
        }
        static get(name, properties, ...rest) {
            if (typeof name === "number") return Material.getByCombinedIndex((name<<4)|(properties ?? 0));
            if (typeof properties === "string" || typeof properties?.fromString==="function") {
                const pairs = [properties, ...rest];
                properties = {};
                if (pairs.length % 2) throw new Error("Missing property value");
                for (let i=0;i<pairs.length;i+=2) properties[pairs[i]] = pairs[i+1];
            }
            const entries = properties instanceof Map ? Array.from(properties) : Object.entries(properties ?? {});
            const props = Object.fromEntries(entries.map(([k,v]) => [String(k),String(v)]).sort());
            const key = JSON.stringify([name,props]);
            if (!materialCache.has(key)) materialCache.set(key,new Material(name,props));
            return materialCache.get(key);
        }
        constructor(name,properties) {
            this.name = String(name);
            this.properties = Object.freeze(properties);
            const split = this.name.indexOf(":");
            this.simpleName = this.name.slice(split+1);
            this.namespace = split < 0 ? "minecraft" : this.name.slice(0,split);
            this.modded = this.namespace !== "minecraft";
        }
        toJSON() { return {name:this.name,properties:this.properties}; }
        getName() { return this.name; }
        getProperties() { return Object.keys(this.properties).length ? stringMap(this.properties) : null; }
        getProperty(key,fallback=null) {
            const typed=typeof key?.fromString==="function";
            const name=typed ? key.name : key;
            if (!Object.hasOwn(this.properties,name)) return fallback;
            return typed ? key.fromString(this.properties[name]) : this.properties[name];
        }
        isPropertySet(key) { return Object.hasOwn(this.properties,key); }
        withProperty(key,value) { return Material.get(this.name,{...this.properties,[key]:String(value)}); }
        withoutProperty(key) { const props = {...this.properties}; delete props[key]; return Material.get(this.name,props); }
        isNamed(name) { return this.name === name; }
        isNotNamed(name) { return !this.isNamed(name); }
        isNamedSameAs(other) { return this.isNamed(other.name); }
        isNotNamedSameAs(other) { return !this.isNamedSameAs(other); }
        isNamedOneOf(...names) {
            if (names.length === 1 && typeof names[0] !== "string") names = Array.from(names[0]);
            return names.includes(this.name);
        }
        isNotNamedOneOf(...names) { return !this.isNamedOneOf(...names); }
        equals(other) { return this === other; }
        hashCode() {
            let properties=0;
            for (const [key,value] of Object.entries(this.properties))
                properties=(properties+(javaStringHash(key)^javaStringHash(value)))|0;
            const legacy=this.blockType===-1 ? 1 : this.blockType*17+this.data;
            return (Math.imul(legacy,4099)+Math.imul(javaStringHash(this.name),37)+properties)|0;
        }
        toString() {
            if (this.label != null) return this.label;
            const parts = Object.entries(this.properties).filter(([,v]) => v !== "false" && v !== "0")
                .map(([k,v]) => v === "true" ? k : k+": "+v);
            return (this.modded ? this.name : this.simpleName)+(parts.length ? "("+parts.join(", ")+")" : "");
        }
        toLegacyString() { return this.legacyLabel ?? this.toString(); }
    }
    for (const row of call("materialCatalog").trimEnd().split("\n")) {
        const [key,name,props,id,data,colour,label,legacyLabel] = row.split("\t");
        let material = Material.get(name,parseProperties(props));
        if (Object.hasOwn(material,"blockType") && (material.blockType!==Number(id) || material.data!==Number(data))) {
            // Java populates ALL_MATERIALS in ascending block/data order.
            // The catalogue is alphabetical, so select the highest ID explicitly.
            const previous=material;
            material=new Material(name,previous.properties);
            if ((Number(id)*16+Number(data))>(previous.blockType*16+previous.data))
                materialCache.set(JSON.stringify([name,previous.properties]),material);
        }
        Object.assign(material,{blockType:Number(id),data:Number(data),colour:Number(colour),label,legacyLabel});
        Material[key] = material;
        if (material.blockType >= 0) numberedMaterials.set(id+":"+data,material);
    }
    Material.WOOLS=Array.from({length:16},(_,i)=>Material.get(35,i));
    for (const sig of ["java.lang.String,java.util.Map","int","int,int","java.lang.String,java.lang.Object[]"])
        Material["get("+sig+")"] = Material.get;
    class MaterialRow {
        constructor(material,count,scale) {
            this.material = material;
            this.occurrence = Number(count)|0;
            this.scale = Math.fround(scale);
            Object.freeze(this);
        }
        toString() { return String(this.material); }
        equals(other) {
            return this.material === other?.material && this.occurrence === other.occurrence && Object.is(this.scale,other.scale);
        }
    }
    function createMix(data,rows) {
        data.index=call("mixedMaterial",{...data,rows});
        return mixedMaterial(data,rows);
    }
    function copyMix(material,name,variation) {
        return createMix({name,variation,mode:material.mode,biome:material.getBiome(),colour:material.getColour(),
            scale:material.getScale(),xSlope:material.getLayerXSlope(),ySlope:material.getLayerYSlope(),
            repeat:material.isRepeat()},material.getRows());
    }
    class MixedMaterial {
        getIcon(scheme) {
            if (scheme==null) return terrainIcon("unknown_pattern");
            const icon=new BufferedImage(16,16,BufferedImage.TYPE_INT_RGB);
            const pixels=new Int32Array(16*16*3);
            const colour=this.getColour();
            for (let x=1;x<15;x++) for (let y=1;y<15;y++) {
                const c=colour ?? scheme.getColour(this.getMaterial(0,x*2,0,15-y*2));
                const i=(x+y*16)*3;
                pixels[i]=(c>>>16)&255;
                pixels[i+1]=(c>>>8)&255;
                pixels[i+2]=c&255;
            }
            icon.getRaster().setPixels(0,0,16,16,pixels);
            return icon;
        }
        constructor(name,input,biome,colour,...options) {
            const single = input instanceof MaterialRow;
            const rows = single ? [input] : Array.from(input);
            const mode = single ? "SIMPLE" : options.length === 0 ? "NOISE" : options.length === 1 ? "BLOBS" : "LAYERED";
            if (single ? options.length : ![0,1,4].includes(options.length)) throw new Error("Invalid MixedMaterial constructor");
            const layered = mode === "LAYERED";
            const data = {name:String(name),biome:Number(biome)|0,colour:colour == null ? null : Number(colour)|0,mode,
                scale:mode === "BLOBS" ? Math.fround(options[0]) : 1,
                variation:layered ? options[0] : null, xSlope:layered ? Number(options[1]) : 0,
                ySlope:layered ? Number(options[2]) : 0, repeat:layered && !!options[3]};
            return createMix(data,rows);
        }
        equals(other) {
            return this === other || (other instanceof MixedMaterial && !!this.getId()?.equals(other.getId()));
        }
        hashCode() { return this.getId().hashCode(); }
        static duplicateNewMaterialsWhile(task) {
            duplicateMaterials=true;
            try { return typeof task==="function" ? task() : task.call(); }
            finally { duplicateMaterials=false; }
        }
        clone() {
            const name = this.name.startsWith("Copy of ") ? this.name : "Copy of "+this.name;
            return copyMix(this,name,this.getVariation()?.clone() ?? null);
        }
        static create(name,material) {
            if (typeof material === "number") material = Material.get(material);
            if (name?.id) name = name.capabilities.contains(Capability.NAME_BASED) ? material.toString() : material.toLegacyString();
            return new MixedMaterial(name,new MaterialRow(material,3,1),-1,null);
        }
    }
    let duplicateMaterials=false;
    class MixedMaterialManager {
        constructor() { this.byId=new Map(); }
        static getInstance() { return materialManager; }
        getMaterials() { return Array.from(this.byId.values()); }
        clear(material) {
            if (!arguments.length) this.byId.clear();
            else if (!this.byId.delete(String(material.getId())))
                throw new Error("IllegalArgumentException: Material "+material+" not registered");
        }
        register(material) {
            const id=material.getId();
            if (id!=null) {
                const key=String(id);
                if (!this.byId.has(key)) this.byId.set(key,material);
                return this.byId.get(key);
            }
            // Pre-UUID materials are identified by their recipe, ignoring name and colour.
            const rows=material.getRows(), noise=material.getVariation();
            for (const other of this.byId.values()) {
                if (other.getBiome()!==material.getBiome() || other.getMode()!==material.getMode() ||
                    other.getScale()!==material.getScale() || other.isRepeat()!==material.isRepeat() ||
                    other.getLayerXSlope()!==material.getLayerXSlope() || other.getLayerYSlope()!==material.getLayerYSlope() ||
                    (noise==null ? other.getVariation()!=null : !noise.equals(other.getVariation()))) continue;
                const existing=other.getRows();
                if (rows.length===existing.length && rows.every((r,i)=>r.equals(existing[i]))) return other;
            }
            return this.registerAsNew(material);
        }
        registerAsNew(material) {
            const copy=copyMix(material,material.getName(),material.getVariation());
            this.byId.set(String(copy.getId()),copy);
            return copy;
        }
    }
    const materialManager=new MixedMaterialManager(), resolvedMaterials=new WeakMap();
    MixedMaterial.Row = MaterialRow;
    MixedMaterial.Mode = MaterialMode;
    // Plants.ALL_PLANTS indices are persisted in PlantLayer.settings.
    const [categoryNames,...plantRows] = call("plantCatalog").trimEnd().split("\n");
    const plantCategory=__plantCategory;
    delete globalThis.__plantCategory;
    const PlantCategory = enumType(categoryNames.split(","));
    class Plant {
        getName() { return this.name; }
        setName() { throw new Error("UnsupportedOperationException: Plant is unmodifiable"); }
        setAttributes() { throw new Error("UnsupportedOperationException: Plant is unmodifiable"); }
        setAttribute() { throw new Error("UnsupportedOperationException: Plant is unmodifiable"); }
        toString() { return this.name; }
        getCategories() { return this.categories.slice(); }
        isValidFoundation(world,x,y,z,check) {
            const base=world.getMaterialAt(x,y,z), realised=this!==Plants.ALL_PLANTS[this.index];
            const special=this===Plants.PUMPKIN || this===Plants.MELON || realised &&
                [Plants.NETHER_WART,Plants.CARVED_PUMPKIN,Plants.JACK_O_LANTERN].includes(Plants.ALL_PLANTS[this.index]);
            let sides=true;
            const category=this.categories[0];
            if (category===PlantCategory.CACTUS || category===PlantCategory.SUGAR_CANE) {
                const around=[[x-1|0,y],[x,y-1|0],[x+1|0,y],[x,y+1|0]];
                sides=category===PlantCategory.SUGAR_CANE ?
                    around.some(([a,b])=>world.getMaterialAt(a,b,z).containsWater()) :
                    around.every(([a,b])=>{
                        const m=world.getMaterialAt(a,b,z+1|0);
                        return !m.isNamed("minecraft:cactus") && m.veryInsubstantial;
                    });
            }
            const above=special ? Material.AIR : world.getMaterialAt(x,y,z+1|0);
            const result=plantCategory({index:this.index,realised,check:!!check,soil:base.name,
                solid:base.solid,opaque:base.opaque,natural:base.natural,sides,
                wet:above.containsWater(),lava:above.isNamed("minecraft:lava")});
            return result==null ? null : PlantCategory.valueOf(result);
        }
        getDefaultGrowth() { return this.defaultGrowth; }
        getMaxGrowth() { return this.maxGrowth; }
        getDimensions() { return new Point3i(1,1,this.height); }
        getOffset() { return new Point3i(0,0,0); }
        getEntities() { return null; }
        getTileEntities() { return null; }
        getAttributes() { return null; }
        getMask() { return true; }
        prepareForExport() {}
        clone() { return this; }
        realise(growth,platform) {
            // Re-sizing a realised aquatic plant keeps the original random
            // kelp age or dripleaf facing while moving its top block.
            const template=Plants.ALL_PLANTS[this.index];
            if (this!==template && (template===Plants.KELP || template===Plants.BIG_DRIPLEAF)) {
                const source=this.sourceState ?? this.stateAt;
                return Object.assign(Object.create(template),{height:growth|0,defaultGrowth:this.defaultGrowth,
                    sourceState:source,stateAt:z=>source(z,growth|0)});
            }
            // SimplePlant inherits Plant.realise(), which returns the same
            // object. The two carved pumpkins override it to randomise facing.
            if (this.maxGrowth===1 && this.height===1 && this!==Plants.CARVED_PUMPKIN && this!==Plants.JACK_O_LANTERN)
                return this;
            const column = __realisePlant(this.index,growth|0,!platform?.capabilities.contains(Capability.NAME_BASED));
            if (!column) throw new RangeError("Invalid plant or growth");
            const [height,stateAt] = column;
            const result=Object.assign(Object.create(Plants.ALL_PLANTS[this.index]),{height,stateAt});
            if (this===Plants.KELP || this===Plants.BIG_DRIPLEAF || this===Plants.BAMBOO || this===Plants.GLOW_BERRIES)
                result.defaultGrowth=growth|0;
            return result;
        }
        getMaterial(x,y,z) {
            this.stateAt ??= __realisePlant(this.index,this.defaultGrowth,true)[1];
            const state = this.stateAt(z);
            return state == null ? Material.get(175,8) : stateMaterial(state);
        }
    }
    const Plants = {ALL_PLANTS:[]};
    plantRows.forEach((row,index) => {
        const [symbol,name,max,def,height,categories] = row.split("\t");
        Plants[symbol] = Object.assign(new Plant(),{index,name,maxGrowth:+max,defaultGrowth:+def,
            height:+height,categories:categories.split(",").map(c => PlantCategory.valueOf(c))});
        Plants.ALL_PLANTS.push(Plants[symbol]);
    });
    class PlantSettings {
        constructor() {
            Object.defineProperty(this,"owners",{value:new Set()});
            this.occurrence = this.growthFrom = this.growthTo = 0;
        }
        observe(layer) { this.owners.add(layer); }
        clone() { return Object.assign(new PlantSettings(),this); }
    }
    PlantSettings.class = {getDeclaredField(name) {
        if (!["occurrence","growthFrom","growthTo"].includes(name)) throw new Error("Unknown plant field " + name);
        function write(o,n) {
            o[name] = n;
            for (const layer of o.owners) layer.sync();
        }
        return {setAccessible() {}, getShort:o => o[name], getInt:o => o[name],
            setShort(o,n) { write(o,n << 16 >> 16); }, setInt(o,n) { write(o,n | 0); }};
    }};
    class PlantLayer extends CustomLayer {
        constructor(name,description,paint) {
            super();
            name = String(name);
            const id = call("newLayerId",name);
            const plants = {id,name,description:description ?? null,colour:solidColour(paint),
                biome:-1,opacity:1,hide:false,export:true,exportIndex:null,palette:"Custom Layers",paletteIndex:null,
                onlyOnValidBlocks:true,generateFarmland:true,settings:Array(Plants.ALL_PLANTS.length).fill(null)};
            const index = call("plantLayer",null,plants);
            return withPattern(wrapLayer({index,id,name,description,plants,priority:35,size:"BIT"}),paint);
        }
        sync() { call("plantLayer",this.index,this.config); }
        update(key,value) { this.config[key] = value; this.sync(); }
        getType() { return "Plants"; }
        setName(name) { this.update("name",this.name = String(name)); }
        setDescription(text) { this.update("description",this.description = text); }
        setOnlyOnValidBlocks(value) { this.update("onlyOnValidBlocks",!!value); }
        isOnlyOnValidBlocks() { return this.config.onlyOnValidBlocks; }
        setGenerateFarmland(value) { this.update("generateFarmland",!!value); }
        isGenerateFarmland() { return this.config.generateFarmland; }
        setSettings(i,value) {
            const previous = this.getSettings(i);
            this.config.settings[i] = value;
            if (previous && !this.config.settings.includes(previous)) previous.owners.delete(this);
            value?.observe(this);
            this.sync();
        }
        getSettings(i) {
            if (i < 0 || i >= this.config.settings.length) throw new RangeError("Invalid plant index");
            return this.config.settings[i];
        }
        getConfiguredPlants() {
            const configured = new HashMap();
            this.config.settings.forEach((v,i) => { if (v?.occurrence > 0) configured.put(Plants.ALL_PLANTS[i],v); });
            return configured;
        }
        getObjectProvider(platform) {
            const lease = __lease(call("plantProvider",this.config.settings),3);
            return {
                __proto__:Bo2ObjectProvider.prototype,
                getName: () => this.getName(),
                setSeed: seed => call("seedPlant",lease(),String(seed)),
                getObject() {
                    const [i,growth] = call("pickPlant",lease());
                    return Plants.ALL_PLANTS[i].realise(growth,platform);
                },
                getAllObjects() { throw new Error("UnsupportedOperationException"); },
                clone() { throw new Error("UnsupportedOperationException"); }
            };
        }
        clone() {
            const id = call("newLayerId",this.name);
            const plants = {...this.config,id,hide:false};
            const index = call("plantLayer",null,plants);
            return withPattern(wrapLayer({index,id,name:this.name,description:this.description,plants,priority:35,size:"BIT"}),clonePaint(this));
        }
    }
    PlantLayer.PlantSettings = PlantSettings;
    const settingTypes = new Map(), treeDefaults = new Map();
    class ExporterSettings {
        constructor(name,data) {
            this.layerName = name;
            this.data = data;
            this.owners = new Set();
        }
        getLayer() { return settingTypes.get(this.layerName).layer; }
        setMinMaxHeight() {}
        setPlatform() {}
        isApplyEverywhere() { return this.data.minimumLevel > 0; }
        changed() { for (const save of this.owners) save(this); }
        clone() {
            return Object.assign(Object.create(Object.getPrototypeOf(this)),this,
                {data:JSON.parse(JSON.stringify(this.data)),owners:new Set()});
        }
    }
    function fields(type,names) {
        for (const key of names) {
            const suffix = key[0].toUpperCase()+key.slice(1);
            const flag = ["export","frostEverywhere","snowUnderTrees","surfaceBreaking","leaveWater","glassCeiling","floodWithLava"].includes(key);
            type.prototype[(flag?"is":"get")+suffix] = function() { return this.data[key]; };
            type.prototype["set"+suffix] = function(value) {
                this.data[key] = flag ? Boolean(value) : key==="defaultFont" ? String(value)
                    : key==="mushroomChance" ? Math.fround(value) : Number(value)|0;
                this.changed();
            };
        }
    }
    class FrostSettings extends ExporterSettings {
        constructor() { super("Frost",{frostEverywhere:false,mode:2,snowUnderTrees:true}); }
        isApplyEverywhere() { return this.isFrostEverywhere(); }
        equals(other) {
            return other instanceof FrostSettings && this.getMode()===other.getMode() &&
                this.isFrostEverywhere()===other.isFrostEverywhere() && this.isSnowUnderTrees()===other.isSnowUnderTrees();
        }
        hashCode() {
            const h=Math.imul(3*23+Number(this.isFrostEverywhere()),23)+this.getMode();
            return (Math.imul(h,23)+Number(this.isSnowUnderTrees()))|0;
        }
    }
    Object.assign(FrostSettings,{MODE_FLAT:0,MODE_RANDOM:1,MODE_SMOOTH:2,MODE_SMOOTH_AT_ALL_ELEVATIONS:3});
    fields(FrostSettings,["mode","frostEverywhere","snowUnderTrees"]);
    class AnnotationsSettings extends ExporterSettings {
        constructor() { super("Annotations",{export:false,defaultFont:"SansSerif",defaultSize:18}); }
        isApplyEverywhere() { return false; }
    }
    fields(AnnotationsSettings,["export","defaultFont","defaultSize"]);
    class RiverSettings extends ExporterSettings {
        constructor() {
            const bed=new MixedMaterial("Riverbed",[
                new MaterialRow(Material.GRASS_BLOCK,650,1),new MaterialRow(Material.GRAVEL,200,1),
                new MaterialRow(Material.CLAY,50,1),new MaterialRow(Material.STONE,100,1)
            ],7,0x0000ff,3);
            super("River",{shoreHeight:2,minDepth:4,maxDepth:7,riverConnectionRadius:10,riverBedMaterial:bed});
        }
        isApplyEverywhere() { return false; }
        getRiverBedMaterial() { return mixedMaterial(this.data.riverBedMaterial); }
        setRiverBedMaterial(value) { this.data.riverBedMaterial=value; this.changed(); }
        clone() { return Object.assign(Object.create(RiverSettings.prototype),this,{data:{...this.data},owners:new Set()}); }
    }
    fields(RiverSettings,["shoreHeight","minDepth","maxDepth","riverConnectionRadius"]);
    class TreeLayerSettings extends ExporterSettings {
        constructor(layer) {
            if (!treeDefaults.has(layer)) throw new Error("Expected a TreeLayer");
            super(layer.getName(),{...treeDefaults.get(layer)});
        }
        clone() {
            const copy=new TreeLayerSettings(this.getLayer());
            copy.data.minimumLevel=this.data.minimumLevel;
            return copy;
        }
    }
    fields(TreeLayerSettings,["minimumLevel","maxWaterDepth","treeChance","mushroomChance","mushroomIncidence","layerStrengthCap"]);

    const Decoration = enumType(["BROWN_MUSHROOM","GLOW_LICHEN","LUSH_CAVE_PATCHES","DRIPSTONE_CAVE_PATCHES"]);
    class CaveDecorationSettings {
        constructor(...flags) {
            if (!flags.length) flags=[true,true,false,false];
            if (flags.length!==4) throw new Error("Expected four decoration flags");
            const enabled={},noise={};
            for (const d of Decoration.values()) if (flags[d.ordinal()]) {
                enabled[d]=null;
                if (d.ordinal()>=2) noise[d]={seed:String(d.ordinal()-2),range:500,roughness:1,scale:2.5};
            }
            this.data={enabled,noise};
        }
        isEnabled(d) { return Object.hasOwn(this.data.enabled,d); }
        isEnabledAt(d,y) {
            const limits=this.data.enabled[d];
            return limits===null || (!!limits && y>=limits[0] && y<=limits[1]);
        }
        clone() { return Object.assign(new CaveDecorationSettings(),{data:this.data}); }
        equals(other) {
            return other instanceof CaveDecorationSettings && Decoration.values().every(d =>
                this.data.enabled[d]===other.data.enabled[d]);
        }
    }
    CaveDecorationSettings.Decoration=Decoration;
    class CaveSettings extends ExporterSettings {
        constructor(name) {
            super(name,{minimumLevel:-2147483648,maximumLevel:2147483647,waterLevel:-2147483648,
                floodWithLava:false,leaveWater:true,surfaceBreaking:name==="Caves",
                decorationSettings:new CaveDecorationSettings().data,[name.toLowerCase()+"EverywhereLevel"]:0});
            if (name!=="Caves") this.data.glassCeiling=false;
        }
        isApplyEverywhere() { return this.data[this.layerName.toLowerCase()+"EverywhereLevel"]>0; }
        clone() {
            const copy=Object.assign(Object.create(Object.getPrototypeOf(this)),this,{owners:new Set(),data:{...this.data}});
            copy.setCaveDecorationSettings(this.getCaveDecorationSettings()?.clone() ?? null);
            return copy;
        }
        equals(other) {
            if (this.constructor!==other?.constructor) return false;
            return Object.keys(this.data).every(key=>key==="decorationSettings" || this.data[key]===other.data[key])
                && beans.equal(this.getCaveDecorationSettings(),other.getCaveDecorationSettings());
        }
        getCaveDecorationSettings() {
            if (!this.data.decorationSettings) return null;
            if (this.decorations?.data!==this.data.decorationSettings)
                this.decorations=Object.assign(new CaveDecorationSettings(),{data:this.data.decorationSettings});
            return this.decorations;
        }
        setCaveDecorationSettings(value) {
            this.decorations=value;
            this.data.decorationSettings=value?.data ?? null;
            this.changed();
        }
    }
    fields(CaveSettings,["waterLevel","minimumLevel","maximumLevel","floodWithLava","leaveWater","surfaceBreaking"]);
    function resourceMaterial(row) {
        return row.legacy==null ? stateMaterial(row.state) : Material.getByCombinedIndex(row.legacy);
    }
    class ResourceSettings extends ExporterSettings {
        constructor(data) { super("Resources",data); }
        isApplyEverywhere() { return this.data.minimum>0; }
        static defaultSettings(platform,anchor,min,max) {
            return new ResourceSettings(call("resourceDefaults",anchor,Number(min),Number(max),platform.id));
        }
        clone() {
            return new ResourceSettings({...this.data, rows:this.data.rows.map(row => ({...row}))});
        }
        getMaterials() {
            if (this.keys) return this.keys;
            const settings=this;
            class Keys extends HashSet {
                remove(material) {
                    if (!super.remove(material)) return false;
                    settings.data.rows=settings.data.rows.filter(r=>resourceMaterial(r)!==material);
                    settings.changed();
                    return true;
                }
                clear() { super.clear(); settings.data.rows=[]; settings.changed(); }
            }
            const keys=new Keys(this.data.rows.map(resourceMaterial));
            keys.add=keys.addAll=()=>{throw new Error("UnsupportedOperationException");};
            this.keys=keys;
            return keys;
        }
        setMinMaxHeight(oldMin,newMin,oldMax,newMax,transform) {
            for (const r of this.data.rows) {
                if (r.max===oldMax-1) r.max=newMax-1;
                else if (r.max>1) r.max=Math.max(newMin,Math.min(newMax-1,transform.transformHeight(r.max)));
            }
            this.changed();
        }
        setPlatform(platform) {
            const version=platform.getAttribute(DefaultPlugin.ATTRIBUTE_MC_VERSION);
            const first={emerald_ore:Constants.V_1_2,ancient_debris:Constants.V_1_15,copper_ore:Constants.V_1_17};
            for (const r of this.data.rows) {
                const minimum=first[stateMaterial(r.state).simpleName] ?? Constants.V_1_1;
                if (!version.isAtLeast(minimum)) r.chance=0;
            }
            this.changed();
        }
        row(material) {
            const row = this.data.rows.find(r => resourceMaterial(r)===material);
            if (!row) throw new Error("Unknown resource material " + material.name);
            return row;
        }
        getMinimumLevel() { return this.data.minimum; }
        setMinimumLevel(n) { this.data.minimum = Number(n)|0; this.changed(); }
        getMinLevel(m) { return this.row(m).min; }
        setMinLevel(m,n) { this.row(m).min = Number(n)|0; this.changed(); }
        getMaxLevel(m) { return this.row(m).max; }
        setMaxLevel(m,n) { this.row(m).max = Number(n)|0; this.changed(); }
        getChance(m) { return this.row(m).chance; }
        setChance(m,n) { this.row(m).chance = Number(n)|0; this.changed(); }
        getSeedOffset(m) { return BigInt(this.row(m).offset); }
    }
    class ExportSettings {
        getClass() { return this.constructor; }
        clone() { return Object.assign(Object.create(Object.getPrototypeOf(this)),this); }
    }
    class BlockBasedExportSettings extends ExportSettings {}
    class JavaExportSettings extends BlockBasedExportSettings {
        static FloatMode=enumType(["DROP","SUPPORT","LEAVE_FLOATING"]);
        constructor(...args) {
            super();
            if (args.length === 0) args = ["DROP","DROP","LEAVE_FLOATING","LEAVE_FLOATING","LEAVE_FLOATING",
                true,true,true,true,true,false,false,true];
            if (args.length !== 13 || (args[10] && !args[9])) throw new Error("Invalid JavaExportSettings");
            // Keep the serialized modes as enum names for the project stream.
            this.modes = Object.freeze(args.slice(0,5).map(mode=>JavaExportSettings.FloatMode.valueOf(mode).name()));
            this.flags = Object.freeze(args.slice(5).map(Boolean));
        }
        withMakeAllLeavesPersistent(value) {
            const flags=this.flags.slice();
            flags[6]=!!value;
            return new JavaExportSettings(...this.modes,...flags);
        }
        equals(other) {
            return other instanceof JavaExportSettings && beans.equal(this.modes,other.modes) && beans.equal(this.flags,other.flags);
        }
    }
    ["Water","Lava","Sand","Gravel","Cement"].forEach((name,i) => {
        JavaExportSettings.prototype["get"+name+"Mode"] = function() { return JavaExportSettings.FloatMode[this.modes[i]]; };
    });
    ["FlowWater","FlowLava","CalculateSkyLight","CalculateBlockLight","CalculateLeafDistance",
        "RemoveFloatingLeaves","MakeAllLeavesPersistent","RemovePlants"].forEach((name,i) => {
        JavaExportSettings.prototype["is"+name] = function() { return this.flags[i]; };
    });
    class ArrayList extends Array {
        constructor(source) {
            super();
            if (typeof source === "number") {
                if (source < 0) throw new RangeError("Negative capacity");
            } else if (source != null) for (const item of source) this.push(item);
        }
        static get [Symbol.species]() { return Array; }
        iterator() {
            let i = 0;
            return {hasNext: () => i < this.length, next: () => {
                if (i >= this.length) throw new Error("No such element");
                return this[i++];
            }};
        }
        contains(value) { return this.some(item => item === value || item?.equals?.(value)); }
        toArray() { return Array.from(this); }
        add(value,item) {
            if (arguments.length === 1) { this.push(value); return true; }
            if (!Number.isInteger(value) || value < 0 || value > this.length) throw new RangeError("Invalid index");
            this.splice(value,0,item);
        }
        addAll(index,values) {
            if (arguments.length === 1) { values = index; index = this.length; }
            if (!Number.isInteger(index) || index < 0 || index > this.length) throw new RangeError("Invalid index");
            const items = Array.from(values);
            if (!items.length) return false;
            this.splice(index,0,...items);
            return true;
        }
        set(index,value) {
            if (!Number.isInteger(index) || index < 0 || index >= this.length) throw new RangeError("Invalid index");
            const previous = this[index];
            this[index] = value;
            return previous;
        }
        remove(value) {
            const byIndex = Number.isInteger(value);
            const index = byIndex ? value : this.findIndex(item => item === value || item?.equals?.(value));
            if (index < 0 || index >= this.length) {
                if (byIndex) throw new RangeError("Invalid index");
                return false;
            }
            const [removed] = this.splice(index,1);
            return byIndex ? removed : true;
        }
        get(i) { return this[i]; }
        isEmpty() { return this.length === 0; }
        size() { return this.length; }
        clear() { this.length = 0; }
    }
    // Arrays.asList permits replacement, while Collections.unmodifiableList
    // rejects it. Both must continue reading from the caller's storage.
    const resizeMethods=new Set(["add","addAll","clear","remove","push","pop","shift","unshift","splice"]);
    function listView(list,replace=false) {
        if (!Array.isArray(list)) throw new TypeError("Expected a list");
        const deny=()=>{ throw new Error("UnsupportedOperationException"); };
        return new Proxy(list,{
            get(target,key,receiver) {
                if (resizeMethods.has(key) || (!replace && key==="set")) return deny;
                if (key==="get") return index=>{
                    if (!Number.isInteger(index) || index<0 || index>=target.length)
                        throw new RangeError("Invalid index");
                    return target[index];
                };
                return key in target ? Reflect.get(target,key,receiver) : ArrayList.prototype[key];
            },
            set(target,key,value) {
                if (replace && typeof key==="string" && /^(0|[1-9][0-9]*)$/.test(key) && Number(key)<target.length)
                    return Reflect.set(target,key,value);
                return deny();
            },
            deleteProperty:deny, defineProperty:deny, setPrototypeOf:deny, preventExtensions:deny
        });
    }
    function asList(...items) {
        return listView(items.length===1 && Array.isArray(items[0]) ? items[0] : items,true);
    }
    class HashMap extends Map {
        constructor(source) { super(typeof source === "number" ? undefined : source); }
        // Retain the original key in the map so iteration and entrySet()
        // still return the Java object passed to the first put().
        storedKey(key) {
            return this.aliases?.get(equalityKey(key)) ?? key;
        }
        set(key,value) {
            if (key instanceof MinecraftCoords || key instanceof Layer || key instanceof Point || key instanceof Tile || key instanceof Path || key instanceof File || key instanceof AttributeKey ||
                key instanceof MixedMaterial || (uuidClass && key instanceof uuidClass)) {
                this.aliases ??= new Map();
                const token=equalityKey(key);
                if (this.aliases.has(token)) key=this.aliases.get(token);
                else this.aliases.set(token,key);
            }
            return super.set(key,value);
        }
        has(key) { return super.has(this.storedKey(key)); }
        delete(key) {
            const stored=this.storedKey(key);
            this.aliases?.delete(equalityKey(key));
            return super.delete(stored);
        }
        clear() { this.aliases?.clear(); super.clear(); }
        size() { return super.size; }
        isEmpty() { return super.size === 0; }
        containsKey(key) { return this.has(key); }
        containsValue(value) { return Array.from(this.values()).includes(value); }
        keySet() { return new HashSet(this.keys()); }
        values() { return ArrayList.from(super.values()); }
        entrySet() {
            return new HashSet(Array.from(this.keys(),key => ({
                getKey: () => key, getValue: () => this.get(key), setValue: value => this.put(key,value)
            })));
        }
        remove(key) { const old = this.get(key); this.delete(key); return old; }
        getOrDefault(key,value) { return this.has(key) ? this.get(key) : value; }
        putAll(other) { for (const [key,value] of other) this.set(key,value); }
        get(key) { return super.get(this.storedKey(key)) ?? null; }
        put(key,value) { const old = this.get(key); this.set(key,value); return old; }
    }
    // WorldPainterSupport.orderedFixups uses a TreeMap ordered by region
    // row, then column. Later put() calls participate in the same ordering.
    class FixupMap extends HashMap {
        static compare(a,b) { return a.y-b.y || a.x-b.x; }
        comparator() { return {compare:FixupMap.compare}; }
        keys() { return Array.from(super.keys()).sort(FixupMap.compare).values(); }
        *entries() { for (const key of this.keys()) yield [key,this.get(key)]; }
        [Symbol.iterator]() { return this.entries(); }
        values() { return new ArrayList(Array.from(this.keys(),k=>this.get(k))); }
        forEach(fn,receiver) { for (const [k,v] of this) fn.call(receiver,v,k,this); }
        firstKey() {
            const first=this.keys().next();
            if (first.done) throw new Error("NoSuchElementException");
            return first.value;
        }
        lastKey() {
            const keys=Array.from(this.keys());
            if (!keys.length) throw new Error("NoSuchElementException");
            return keys[keys.length-1];
        }
    }
    class Properties extends HashMap {
        setProperty(name,value) { return this.put(String(name),String(value)); }
        getProperty(name,fallback=null) { return this.get(name) ?? fallback; }
        stringPropertyNames() { return this.keySet(); }
        clone() { return new Properties(this); }
    }
    function fixedMap(...pairs) {
        if (pairs.length % 2) throw new TypeError("Expected key/value pairs");
        const map = new HashMap();
        for (let i = 0; i < pairs.length; i += 2) {
            if (pairs[i] == null || pairs[i+1] == null) throw new TypeError("Null key or value");
            if (map.has(pairs[i])) throw new Error("Duplicate key");
            map.set(pairs[i],pairs[i+1]);
        }
        const immutable = () => { throw new Error("UnsupportedOperationException"); };
        for (const method of ["put","set","delete","remove","putAll","clear"])
            Object.defineProperty(map,method,{value:immutable});
        return map;
    }
    class JavaFloat extends Number {
        constructor(n) { super(Math.fround(n)); }
        static valueOf(n) { return Math.fround(n); }
        static parseFloat(n) { return Math.fround(Number(n)); }
        floatValue() { return Number(this); }
        doubleValue() { return Number(this); }
        intValue() { return Number(this)|0; }
    }
    JavaFloat.TYPE = "float";
    // ScriptingTool installs params and DataSize as Map bindings. Preserve
    // property-style reads and writes alongside calls such as params.get().
    function stringMap(entries) {
        const data=Object.create(null),keys=new Set();
        let capacity=16;
        function put(key,value) {
            key=String(key);
            const old=data[key] ?? null;
            keys.add(key);
            if (keys.size>capacity*0.75) capacity*=2;
            data[key]=value;
            return old;
        }
        for (const [k,v] of Array.isArray(entries)?entries:Object.entries(entries)) put(k,v);
        function ordered() {
            const bucket=key=>{
                let h=0;
                for (let i=0;i<key.length;i++) h=(Math.imul(31,h)+key.charCodeAt(i))|0;
                return (h^(h>>>16))&(capacity-1);
            };
            return Array.from(keys).sort((a,b)=>bucket(a)-bucket(b));
        }
        const methods={
            get:k=>data[k] ?? null,
            getOrDefault:(k,v)=>Object.hasOwn(data,k)?data[k]:v,
            size:()=>keys.size,
            isEmpty:()=>keys.size===0,
            containsKey:k=>Object.hasOwn(data,k),
            containsValue:v=>Object.values(data).includes(v),
            keySet:()=>new HashSet(ordered()),
            values:()=>new ArrayList(ordered().map(k=>data[k])),
            entrySet:()=>new HashSet(ordered().map(k=>({
                getKey:()=>k,getValue:()=>data[k],setValue:v=>put(k,v)
            }))),
            forEach(fn) { for (const key of ordered()) fn(key,data[key]); },
            put,
            putAll(map) {
                if (map instanceof Map) for (const [k,v] of map) put(k,v);
                else if (map.entrySet) for (const e of map.entrySet()) put(e.getKey(),e.getValue());
                else for (const [k,v] of Object.entries(map)) put(k,v);
            },
            putIfAbsent(k,v) { return data[k] ?? put(k,v); },
            remove(k) { const old=methods.get(k); keys.delete(String(k)); delete data[k]; return old; },
            clear() { for (const k of keys) delete data[k]; keys.clear(); }
        };
        return new Proxy(data,{
            get:(obj,key)=>Object.hasOwn(obj,key)?obj[key]:methods[key],
            set(obj,key,value) { put(key,value); return true; },
            deleteProperty(obj,key) { methods.remove(key); return true; },
            ownKeys:ordered
        });
    }
    globalThis.params=stringMap(globalThis.params);
    globalThis.DataSize=stringMap(LayerDataSize.values().map(v=>[v.name(),v]));
    class Point3i {
        constructor(x=0,y=0,z=0) {
            if (typeof x==="object") [x,y,z]=Array.isArray(x) || ArrayBuffer.isView(x) ? x : [x.x,x.y,x.z];
            Object.assign(this,{x:x|0,y:y|0,z:z|0});
        }
        equals(p) { return p instanceof Point3i && p.x===this.x && p.y===this.y && p.z===this.z; }
    }
    const Integer = {TYPE:"int", valueOf: n => Number(n) | 0};
    const WPObject = {
        COLLISION_MODE_ALL:1, COLLISION_MODE_SOLID:2, COLLISION_MODE_NONE:3,
        LEAF_DECAY_NO_CHANGE:1, LEAF_DECAY_ON:2, LEAF_DECAY_OFF:3,
        HEIGHT_MODE_TERRAIN:1, HEIGHT_MODE_FIXED:2
    };
    const attributeKeys = new Map();
    for (const [symbol,key,value] of [
        ["OFFSET","offset",new Point3i(0,0,0)],["FILE","file",null],
        ["REPLACE_WITH_AIR","replaceWithAir",null],["REPLACE_WITH_AIR_MATERIAL","replaceWithAirMaterial",null],
        ["RANDOM_ROTATION","randomRotation",true],["NEEDS_FOUNDATION","needsFoundation",true],
        ["SPAWN_IN_WATER","spawnInWater",false],["SPAWN_IN_LAVA","spawnInLava",false],
        ["SPAWN_ON_LAND","spawnOnLand",true],["SPAWN_ON_WATER","spawnOnWater",false],
        ["SPAWN_ON_LAVA","spawnOnLava",false],["FREQUENCY","frequency",100],
        ["SPAWN_ON_WATER_NO_COLLIDE","spawnOnWater.noCollide",false],
        ["COLLISION_MODE","collisionMode",2],["UNDERGROUND_MODE","undergroundMode",1],
        ["LEAF_DECAY_MODE","leafDecay",1],["EXTEND_FOUNDATION","extendFoundation",false],
        ["RANDOM_ROTATION_ONLY","randomRotationOnly",false],["RANDOM_MIRRORING_ONLY","randomMirroringOnly",false],
        ["HEIGHT_MODE","heightMode",1],["VERTICAL_OFFSET","verticalOffset",0],["Y_VARIATION","yVariation",0],
        ["CONNECT_BLOCKS","connectBlocks",false],["MANAGE_WATERLOGGED","manageWaterlogged",true]
    ]) {
        const attr = new AttributeKey("WPObject."+key,value);
        WPObject["ATTRIBUTE_"+symbol] = attr;
        attributeKeys.set(attr.key,attr);
    }
    // A script can retain and mutate the offset, replacement array or a
    // collection stored under a custom key without calling setAttribute.
    const trackedModels=new Set();
    function rememberModelValue(model,key,value) {
        const snapshots=model.attrs.snapshots;
        if (value!=null && typeof value==="object" && !(value instanceof Material) && !(value instanceof File)) {
            const encoded=value instanceof Point3i ? [value.x,value.y,value.z] : attributes.encode(value);
            snapshots.set(key,JSON.stringify(encoded));
            trackedModels.add(model);
        } else {
            snapshots.delete(key);
            if (!snapshots.size) trackedModels.delete(model);
        }
    }
    function flushModel(model) {
        model=volumes.resolve(model);
        if (model.source) flushModel(model.source);
        for (const [key,before] of model.attrs.snapshots) {
            const value=model.attrs.get(key);
            const encoded=value instanceof Point3i ? [value.x,value.y,value.z] : attributes.encode(value);
            if (JSON.stringify(encoded)!==before) model.attrs.set(key,value);
        }
    }
    class ModelAttributes extends HashMap {
        constructor(model) { super(); this.model = model; this.snapshots=new Map(); }
        set(key,value) {
            const attr = attributeKeys.get(key) ?? new AttributeKey(key);
            this.model.write(attr,value);
            return this;
        }
        delete(key) {
            if (!this.has(key)) return false;
            this.set(key,null);
            return true;
        }
        clear() { for (const key of Array.from(this.keys())) this.delete(key); }
    }
    class Model {
        constructor(file) { return Model.from(...call("loadModel",file.path)); }
        static from(index,info,source) {
            const type = info.wrapper ? {rotate:RotatedObject,mirror:MirroredObject,skew:SkewedObject}[info.wrapper.kind] :
                info.className === GenericObject.getName() ? GenericObject :
                objectClasses.get(info.className) ?? Model;
            const model = Object.assign(Object.create(type.prototype),{index,name:info.name,size:info.size,modelClass:info.className});
            if (info.wrapper) {
                model.transform = info.wrapper;
                model.source = source ?? Model.from(...call("childModel",index));
                model.platform = Platform.getById(info.wrapper.platform);
            }
            const attrs = model.attrs = new ModelAttributes(model);
            for (const [key,value] of Object.entries(info.attributes)) {
                const full = "WPObject."+key;
                Map.prototype.set.call(attrs,full,typeof attributeKeys.get(full)?.defaultValue === "boolean" ? !!value : value);
            }
            for (const [key,items] of info.extra ?? []) {
                if (!attributeKeys.has(key)) {
                    Map.prototype.set.call(attrs,key,attributes.decode(items));
                }
            }
            if (info.offset) Map.prototype.set.call(attrs,"WPObject.offset",new Point3i(...info.offset));
            if (info.file) Map.prototype.set.call(attrs,"WPObject.file",new File(info.file));
            if (info.ignoreAir!=null) Map.prototype.set.call(attrs,"Structure.ignoreAir",info.ignoreAir);
            if (info.replaceWithAir) Map.prototype.set.call(attrs,"WPObject.replaceWithAir",Int32Array.from(info.replaceWithAir));
            if (info.replaceWithAirMaterial) Map.prototype.set.call(attrs,"WPObject.replaceWithAirMaterial",stateMaterial(info.replaceWithAirMaterial));
            if (!info.wrapper) for (const [key,value] of attrs) rememberModelValue(model,key,value);
            return model;
        }
        getName() { return this.name; }
        setName(name) { call("editModel",this.index,{name:String(name)}); this.name = String(name); }
        getDimensions() { return new Point3i(...this.size); }
        getEntities() { return entities.get(this,false); }
        getTileEntities() { return entities.get(this,true); }
        prepareForExport() {}
        guessConnectBlocks() {
            if (call("guessModelConnections",this.index)) this.setAttribute(WPObject.ATTRIBUTE_CONNECT_BLOCKS,true);
        }
        guessManageWaterlogged() {
            this.visitBlocks((object,x,y,z,m) => {
                if (m.getProperty("waterlogged") !== "true") return true;
                this.setAttribute(WPObject.ATTRIBUTE_MANAGE_WATERLOGGED,false);
                return false;
            });
        }
        getOffset() { return this.getAttribute(WPObject.ATTRIBUTE_OFFSET); }
        getMaterial(x,y,z) {
            const state = call("modelMaterial",this.index,[x,y,z],false);
            return state == null ? null : Array.isArray(state) ? Material.get(...state) : stateMaterial(state);
        }
        guestimateOffset() {
            const point = call("guessModelOffset",this.index);
            return point && new Point3i(...point);
        }
        getMask(x,y,z) { return call("modelMaterial",this.index,[x,y,z],true) != null; }
        getAttributes() { return this.attrs.isEmpty() ? null : this.attrs; }
        hasAttribute(key) { return this.attrs.has(key.key); }
        getAttribute(key) { return key.get(this.attrs); }
        setAttributes(attrs) {
            const values = Array.from(attrs ?? []);
            this.attrs.clear();
            for (const [key,value] of values) this.attrs.set(key,value);
        }
        setAttribute(key,value) {
            if (!key) throw new Error("Unknown WPObject attribute");
            this.write(key,value);
        }
        write(key,value) {
            const name = key.key.slice("WPObject.".length);
            const known=attributeKeys.get(key.key);
            let edit;
            if (!known) edit={extra:[key.key,value==null ? null : attributes.encode(value)]};
            else if (known === WPObject.ATTRIBUTE_OFFSET) edit = {offset:value && [value.x,value.y,value.z]};
            else if (known === WPObject.ATTRIBUTE_FILE) edit = {file:value?.path ?? null};
            else if (key.key === Structure.ATTRIBUTE_IGNORE_AIR.key) edit = {ignoreAir:value==null ? null : !!value};
            else if (key.key === WPObject.ATTRIBUTE_REPLACE_WITH_AIR.key) {
                if (value!=null && value.length!==2) throw new Error("Expected block ID and data");
                edit = {replaceWithAir:value==null ? null : Array.from(value,n=>n|0)};
            } else if (key.key === WPObject.ATTRIBUTE_REPLACE_WITH_AIR_MATERIAL.key) {
                if (value!=null && !(value instanceof Material)) throw new TypeError("Expected Material");
                edit = {replaceWithAirMaterial:value ?? null};
            }
            else edit = {attribute:[name,value == null ? null : Number(value)|0]};
            call("editModel",this.index,edit);
            if (value == null) Map.prototype.delete.call(this.attrs,key.key);
            else Map.prototype.set.call(this.attrs,key.key,value);
            rememberModelValue(this,key.key,value);
        }
        clone() {
            flushModel(this);
            entities.sync(this);
            const copy = Object.assign(Object.create(Object.getPrototypeOf(this)),this,{index:call("cloneModel",this.index)});
            entities.cloned(this,copy);
            copy.attrs = new ModelAttributes(copy);
            for (const [k,v] of this.attrs) {
                Map.prototype.set.call(copy.attrs,k,v);
                if (!copy.source) rememberModelValue(copy,k,v);
            }
            return copy;
        }
    }
    class GenericObject extends Model {
        constructor(name,w,l,h,data,mobs=null,tiles=null,attrs=null) {
            const copying=arguments.length===1;
            if (copying) {
                const object=name, size=object.getDimensions();
                w=size.x; l=size.y; h=size.z;
                name=object.getName();
                attrs=object.getAttributes();
                data=new Array(w*l*l).fill(null);
                for (let x=0;x<w;x++) for (let y=0;y<l;y++) for (let z=0;z<h;z++) {
                    if (!object.getMask(x,y,z)) continue;
                    // The Java copy constructor allocates dimX * dimY * dimY.
                    if (z>=l) throw new RangeError("ArrayIndexOutOfBoundsException");
                    data[x+w*(y+l*z)]=object.getMaterial(x,y,z);
                }
                mobs=object.getEntities();
                tiles=object.getTileEntities();
            }
            if (![w,l,h].every(n=>Number.isInteger(n) && n>0) || w*l*(copying?l:h)!==data?.length)
                throw new RangeError("IllegalArgumentException: invalid GenericObject dimensions");
            const palette=[], ids=new Map();
            const cells=Array.from(data,m=>{
                if (m==null) return 0;
                if (!(m instanceof Material)) throw new TypeError("Expected Material");
                if (!ids.has(m)) ids.set(m,palette.push(m));
                return ids.get(m);
            });
            const model=Model.from(...call("genericModel",String(name),[w,l,h],palette,cells,copying));
            if (attrs!=null) model.setAttributes(attrs);
            entities.initialise(model,false,mobs);
            entities.initialise(model,true,tiles);
            return model;
        }
        static getName() { return "org.pepsoft.worldpainter.objects.GenericObject"; }
        static getSimpleName() { return "GenericObject"; }
        getClass() { return GenericObject; }
        setAttribute(key,value) {
            this.write(key,beans.equal(value,key.defaultValue) ? null : value);
        }
    }
    class WrappedModel extends Model {
        constructor(object,spec) {
            const native=volumes.resolve(object);
            if (!(native instanceof Model)) throw new TypeError("Expected a WorldPainter model");
            flushModel(native);
            entities.sync(native);
            const [index,info] = call("wrapModel",native.index,spec);
            return Model.from(index,info,object);
        }
        static getSimpleName() { return this.name; }
        static getName() { return "org.pepsoft.worldpainter.objects."+this.name; }
        getClass() { return this.constructor; }
        getName() { return this.source.getName(); }
        setName() { throw new Error("UnsupportedOperationException"); }
        setAttribute() { throw new Error("UnsupportedOperationException"); }
        setAttributes() { throw new Error("UnsupportedOperationException"); }
        getMask(x,y,z) { return this.source.getMask(...this.translate(x,y,z),z); }
        getMaterial(x,y,z) {
            const m = this.source.getMaterial(...this.translate(x,y,z),z);
            const t = this.transform;
            if (t.kind==="rotate") return t.steps ? m.rotate(t.steps,this.platform) : m;
            if (t.kind==="mirror") return m.mirror(t.y ? Direction.EAST : Direction.SOUTH,this.platform);
            return m;
        }
        getEntities() {
            const list = this.source.getEntities(), t = this.transform;
            if (list==null || t.steps===0) return list;
            return ArrayList.from(list,original=>{
                const entity = t.kind==="rotate" ? original.rotate(t.steps) : original.mirror(t.y);
                const [x,height,y] = original.getRelPos();
                const [tx,ty] = this.forward(x,y,0);
                entity.setRelPos([tx,height,ty]);
                return entity;
            });
        }
        getTileEntities() {
            const list = this.source.getTileEntities();
            if (list==null || this.transform.steps===0) return list;
            return ArrayList.from(list,original=>{
                const entity = original.clone();
                const [x,y] = this.forward(original.getX(),original.getZ(),1);
                entity.setX(x);
                entity.setZ(y);
                return entity;
            });
        }
    }
    class RotatedObject extends WrappedModel {
        constructor(object,steps,platform) { super(object,{kind:"rotate",steps,platform:platform.id}); }
        translate(x,y) {
            const [w,l] = this.size;
            switch (this.transform.steps) {
                case 1: return [y,w-x-1];
                case 2: return [w-x-1,l-y-1];
                case 3: return [l-y-1,x];
                default: return [x,y];
            }
        }
        // Entity positions are continuous. Tile entities use block indices.
        forward(x,y,k) {
            const [w,l] = this.size;
            switch (this.transform.steps) {
                case 1: return [w-y-k,x];
                case 2: return [w-x-k,l-y-k];
                case 3: return [y,l-x-k];
                default: return [x,y];
            }
        }
    }
    class MirroredObject extends WrappedModel {
        constructor(object,y,platform) { super(object,{kind:"mirror",y:!!y,platform:platform.id}); }
        translate(x,y) { return this.forward(x,y,1); }
        forward(x,y,k) { return this.transform.y ? [x,this.size[1]-y-k] : [this.size[0]-x-k,y]; }
    }
    class SkewedObject extends WrappedModel {
        constructor(object,x,y) { super(object,{kind:"skew",x,y}); }
        getAttributes() { return this.attrs; }
        getEntities() { throw new Error("UnsupportedOperationException"); }
        getTileEntities() { throw new Error("UnsupportedOperationException"); }
        translate(x,y,z) {
            const dx = this.size[0]-this.source.size[0], dy = this.size[1]-this.source.size[1];
            return [x-Math.trunc(Math.fround(z*this.transform.x))+Math.min(0,dx),
                    y-Math.trunc(Math.fround(z*this.transform.y))+Math.min(0,dy)];
        }
        getMask(x,y,z) {
            const [sx,sy] = this.translate(x,y,z);
            return sx>=0 && sx<this.source.size[0] && sy>=0 && sy<this.source.size[1] && this.source.getMask(sx,sy,z);
        }
    }
    class FileModel extends Model {
        static getName() { return "org.pepsoft.worldpainter.layers.bo2."+this.name; }
        static getSimpleName() { return this.name; }
        static isInstance(value) { return value instanceof this; }
        getClass() { return this.constructor; }
        static load(name,file) {
            if (arguments.length===1) { file=name; name=null; }
            else if (arguments.length!==2 || (this===Structure && file instanceof File))
                throw new TypeError("Unsupported "+this.name+".load arguments");
            return Model.from(...inputs.load(this.format,name,file));
        }
    }
    class DirectProvider extends FileModel {
        getAllObjects() { return readOnlyList([this]); }
        getObject() { return this; }
        setSeed() {}
    }
    class Bo2Object extends DirectProvider { static format="bo2"; }
    class Bo3Object extends DirectProvider { static format="bo3"; }
    class Schematic extends DirectProvider {
        static format="schematic";
        constructor(name,tag,attrs=null) {
            const model=Model.from(...call("modelCompound","schematic",String(name),entities.encode(tag)));
            if (attrs!=null) {
                // WPCore adds a nonzero inferred offset to the supplied map
                // and then infers connectBlocks from the decoded materials.
                for (const [key,value] of model.attrs) attrs.set(key,value);
                model.setAttributes(attrs);
            }
            return model;
        }
    }
    class Structure extends DirectProvider {
        static format="nbt";
        static getName() { return "org.pepsoft.worldpainter.layers.bo2.Structure"; }
        static getSimpleName() { return "Structure"; }
        getClass() { return Structure; }
    }
    Structure.ATTRIBUTE_IGNORE_AIR=new AttributeKey("Structure.ignoreAir",true);
    attributeKeys.set(Structure.ATTRIBUTE_IGNORE_AIR.key,Structure.ATTRIBUTE_IGNORE_AIR);
    class Schem extends FileModel {
        constructor(tag,fallback) {
            const model=Model.from(...call("modelCompound","schem",String(fallback),entities.encode(tag)));
            // Schem removes the decoded block and entity payloads from the
            // original tag. Version 3 stores its palette inside Blocks.
            const root=tag.getValue().size()===1 && tag.containsTag("Schematic") ? tag.getTag("Schematic") : tag;
            const version=root.getTag("Version").getValue();
            const fields=version===3 ? ["Blocks","Entities"] : version===2 ?
                ["Palette","BlockData","BlockEntities","Entities"] : ["Palette","BlockData","TileEntities"];
            for (const key of fields) root.setTag(key,null);
            return model;
        }
        static load(input,fallback=null) {
            if (arguments.length!==(input instanceof File ? 1 : 2))
                throw new TypeError("Unsupported Schem.load arguments");
            return Model.from(...inputs.load("schem",fallback,input));
        }
        static getName() { return "org.pepsoft.worldpainter.layers.bo2.Schem"; }
        static getSimpleName() { return "Schem"; }
        getClass() { return Schem; }
        getAllMaterials() {
            return new HashSet(call("schemPalette",this.index).map(m=>m==null ? null : stateMaterial(m)));
        }
    }
    const objectClasses=new Map([Bo2Object,Bo3Object,Schematic,Structure,Schem].map(t=>[t.getName(),t]));
    // WPObject's default visitor is ordered by height, then x, then y.
    // A false callback result stops iteration immediately.
    for (const type of [Model,Plant]) {
        type.prototype.visitBlocks = function(visitor) {
            const visit = typeof visitor === "function" ? visitor : visitor.visitBlock.bind(visitor);
            if (this instanceof Model) {
                const positions = call("sparseModelPositions",this.index);
                if (positions) {
                    for (const [x,y,z] of positions) {
                        if (!visit(this,x,y,z,this.getMaterial(x,y,z))) return false;
                    }
                    return true;
                }
            }
            const d = this.getDimensions();
            for (let z=0;z<d.z;z++) for (let x=0;x<d.x;x++) for (let y=0;y<d.y;y++) {
                if (this.getMask(x,y,z) && !visit(this,x,y,z,this.getMaterial(x,y,z))) return false;
            }
            return true;
        };
        type.prototype.getAllMaterials = function() {
            const materials = new HashSet();
            this.visitBlocks((object,x,y,z,m) => materials.add(m));
            return materials;
        };
    }
    Plant.prototype.getAttribute = function(key) { return key.defaultValue; };
    Plant.prototype.hasAttribute = function() { return false; };
    Plant.prototype.guestimateOffset = function() { return this.getOffset(); };
    // DefaultCustomObjectProvider publishes keys and extensions in different orders.
    const objectTypes=readOnlyList([Bo2Object,Bo3Object,Structure,Schematic,Schem].map(type=>type.getName()));
    const objectExtensions=readOnlyList(["bo2","bo3","schematic","nbt","schem"]);
    function objectSuffix(name) {
        return name.substring(name.lastIndexOf(".")+1).toLowerCase();
    }
    class CustomObjectProvider {
        getClass() { return this.constructor; }
    }
    class DefaultCustomObjectProvider extends CustomObjectProvider {
        getName() { return "DefaultCustomObjects"; }
        getVersion() { return __version; }
        getUUIDs() { return null; }
        getMinimumWorldPainterVersion() { return null; }
        getProperties() { return new Properties([["name",this.getName()],["version",this.getVersion()]]); }
        init() {}
        getKeys() { return objectTypes; }
        getSupportedExtensions() { return objectExtensions; }
        loadObject(file) {
            const name=file.getName(), suffix=objectSuffix(name);
            // The manager trims a lookup key, but the provider checks the
            // original filename including the dot before opening the file.
            if (!name.includes(".") || !objectExtensions.includes(suffix))
                throw new Error('Not a supported filename extension: "'+name+'"');
            return Model.from(...inputs.load(suffix,null,file));
        }
    }
    const defaultObjects=new DefaultCustomObjectProvider();
    class UniversalFileFilter {
        getClass() { return UniversalFileFilter; }
        accept(file,name) {
            if (arguments.length===1) {
                if (file.isDirectory()) return true;
                name=file.getName();
            }
            return objectExtensions.includes(objectSuffix(name));
        }
        getDescription() { return "Custom Object Files("+objectExtensions.map(ext=>"*."+ext).join(", ")+")"; }
    }
    class CustomObjectManager {
        static getInstance() { return objectManager; }
        getClass() { return CustomObjectManager; }
        getAllSupportedExtensions() { return new ArrayList(defaultObjects.getSupportedExtensions()); }
        loadObject(file) {
            const ext=objectSuffix(file.getName()).replace(/^[\x00-\x20]+|[\x00-\x20]+$/g,"");
            if (!objectExtensions.includes(ext)) throw new Error("Extension "+ext+" not supported");
            return defaultObjects.loadObject(file);
        }
        getFileFilter() { return new UniversalFileFilter(); }
    }
    CustomObjectManager.UniversalFileFilter=UniversalFileFilter;
    const objectManager = new CustomObjectManager();
    class Bo2ObjectProvider {
        static getName() { return "org.pepsoft.worldpainter.layers.bo2.Bo2ObjectProvider"; }
        static getSimpleName() { return "Bo2ObjectProvider"; }
        static isInstance(value) { return value instanceof this; }
        static isAssignableFrom(type) {
            return type===this || type===Bo2ObjectTube || type?.prototype instanceof DirectProvider;
        }
        static [Symbol.hasInstance](value) {
            return value instanceof DirectProvider || value instanceof Bo2ObjectTube ||
                Bo2ObjectProvider.prototype.isPrototypeOf(value);
        }
    }
    // Bo2ObjectTube exposes Collections.unmodifiableList, a live view of
    // the caller's list. The picker retains the original object references.
    const tubeSelections=new WeakMap();
    function syncObjectMembers(wi) {
        for (const [index,layer] of layerHandles) {
            if (!(layer instanceof Bo2Layer)) continue;
            const provider=layer.provider, selection=tubeSelections.get(provider);
            if (!selection) continue;
            const members=provider.getAllObjects(), original=selection.objects;
            // Once changed, also propagate a later return to the initial list.
            if (!selection.changed && members.length===original.length &&
                original.every((object,i)=>members[i]===object)) continue;
            selection.changed=true;
            call("objectMembers",wi,index,Array.from(members,m=>m==null ? null : volumes.resolve(m).index));
        }
    }
    class Bo2ObjectTube {
        static getName() { return "org.pepsoft.worldpainter.layers.bo2.Bo2ObjectTube"; }
        static getSimpleName() { return "Bo2ObjectTube"; }
        static isInstance(value) { return value instanceof this; }
        constructor(name, objects, frequencies=null) {
            this.name = String(name);
            const original=Array.from(objects);
            this.objects=listView(Array.isArray(objects) ? objects : original);
            const weights=frequencies ?? original.map(m=>m.getAttribute(WPObject.ATTRIBUTE_FREQUENCY));
            tubeSelections.set(this,{objects:original,weights,changed:false});
            this.pick = __objectPicker(weights);
        }
        getClass() { return Bo2ObjectTube; }
        static load(name,files) {
            if (arguments.length === 1) { files = name; name = files.getName(); }
            if (files instanceof File) files = files.listFiles(objectManager.getFileFilter());
            if (files) files = Array.from(files);
            if (!files?.length) throw new Error("Cannot create an object tube with no objects");
            return new Bo2ObjectTube(name,Array.from(files,file => objectManager.loadObject(file)));
        }
        getName() { return this.name; }
        getAllObjects() { return this.objects; }
        setSeed(seed) {
            if (this.pick(String(seed)) == null) throw new Error("Invalid seed");
        }
        getObject() {
            const i = this.pick();
            if (i == null) throw new Error("Object weight must be positive");
            return tubeSelections.get(this).objects[i];
        }
        clone() { return new Bo2ObjectTube(this.name,this.objects.map(obj => obj.clone())); }
    }
    function installProvider(index,config,provider) {
        const selection=tubeSelections.get(provider);
        const objects=Array.from(selection?.objects ?? provider.getAllObjects(),m=>volumes.resolve(m).index);
        return call("objectLayer",index,config,provider.getName(),objects,selection?.weights ?? null);
    }
    class Bo2Layer extends CustomLayer {
        constructor(provider,description,paint) {
            super();
            const name = provider.getName(), id = call("newLayerId",name);
            const objectLayer = {id,name,description:description ?? null,colour:solidColour(paint),
                biome:-1,opacity:1,hide:false,export:true,exportIndex:null,palette:"Custom Layers",paletteIndex:null,
                density:20,gridX:1,gridY:1,randomDisplacement:0};
            return withPattern(Bo2Layer.create(objectLayer,provider),paint);
        }
        static create(objectLayer,provider) {
            const {name,id,description} = objectLayer;
            const index = installProvider(null,objectLayer,provider);
            const layer = wrapLayer({index,id,name,description,objectLayer,priority:50,size:"NIBBLE"});
            layer.provider = provider;
            return layer;
        }
        getType() { return "Custom Objects"; }
        getFiles() { return readOnlyList((this.config.files ?? []).map(f => new File(f))); }
        getObjectProvider() {
            if (!this.provider) {
                const [name,models,order,weights] = call("objectProvider",this.index);
                const objects = models.map(pair => Model.from(...pair));
                this.provider = weights==null ? objects[0] : new Bo2ObjectTube(name,order.map(i => objects[i]),weights);
            }
            return this.provider;
        }
        setObjectProvider(provider) {
            const name = provider.getName(), description = "Custom "+name+" objects";
            const config = {...this.config,name,description,files:[]};
            installProvider(this.index,config,provider);
            Object.assign(this,{provider,config,name,description});
        }
        update(key,value) {
            this.config[key] = value;
            call("objectLayer",this.index,this.config);
        }
        setName(name) { this.update("name",this.name = String(name)); }
        setDescription(text) { this.update("description",this.description = text); }
        clone() {
            return withPattern(Bo2Layer.create({...this.config,id:call("newLayerId",this.name),hide:false},this.getObjectProvider().clone()),clonePaint(this));
        }
    }
    for (const name of ["Density","GridX","GridY","RandomDisplacement"]) {
        const key = name[0].toLowerCase()+name.slice(1);
        Bo2Layer.prototype["get"+name] = function() { return this.config[key]; };
        Bo2Layer.prototype["set"+name] = function(value) { this.update(key,Number(value)|0); };
    }
    const colorModels=__colorModels();
    delete globalThis.__colorModels;
    class BufferedImage {
        constructor(width,height,type,model) {
            if (arguments.length===4 && (!(model instanceof colorModels.IndexColorModel) ||
                ![12,13].includes(type) || model.getTransferType()!==0))
                throw new Error("IllegalArgumentException: incompatible index colour model");
            if (type !== BufferedImage.TYPE_INT_ARGB) {
                const bitmap = call("newBitmap",width,height,type,model?.palette);
                bitmap.handle = __lease(bitmap.index);
                return Object.assign(BufferedImage.fromBitmap(bitmap),{type,model});
            }
            this.width = Number(width);
            this.height = Number(height);
            this.type=type;
            this.canvas = __lease(call("newImage",this.width,this.height),1);
        }
        static fromCanvas(width,height,index) {
            return Object.assign(Object.create(BufferedImage.prototype),{width,height,type:2,canvas:__lease(index,1)});
        }
        static fromBitmap(bitmap) {
            return Object.assign(Object.create(BufferedImage.prototype),{width:bitmap.width,height:bitmap.height,bitmap});
        }
        // Keep original raster samples (including 16-bit DEMs) for reading.
        // Create an editable ARGB canvas only if a drawing operation needs it.
        handle() {
            this.canvas ??= __lease(call("bitmapCanvas",this.bitmap.handle()),1);
            return this.canvas();
        }
        snapshot() {
            if (!this.bitmap) {
                this.bitmap = call("imageSnapshot",this.handle());
                this.bitmap.handle = __lease(this.bitmap.index);
            }
            return this.bitmap;
        }
        rasterChanged(keepCanvas=false) {
            this.bitmap.revision=(this.bitmap.revision ?? 0)+1;
            this.revision=(this.revision ?? 0)+1;
            if (!keepCanvas) this.canvas=null;
            heightMaps.changed();
        }
        changed(x,y,w,h) {
            // Drawing works in ARGB, but the underlying image must retain
            // its original palette, sample precision and band count.
            if (this.bitmap && this.getType()!==BufferedImage.TYPE_INT_ARGB) {
                call("syncDraw",this.bitmap.handle(),this.handle(),[x,y,w,h]);
                this.rasterChanged(true);
            } else {
                this.revision=(this.revision ?? 0)+1;
                if (this.bitmap) { this.bitmap=null; heightMaps.changed(); }
            }
        }
        getWidth() { return this.width; }
        getHeight() { return this.height; }
        getClass() { return BufferedImage; }
        getSampleModel() { return this.samples ??= new colorModels.SampleModel(this); }
        getColorModel() { return this.model ??= colorModels.model(this); }
        getTransparency() { return this.getColorModel().getTransparency(); }
        isAlphaPremultiplied() { return false; }
        getMinX() { return 0; }
        getMinY() { return 0; }
        getType() {
            if (this.type!=null) return this.type;
            if (!this.bitmap) return BufferedImage.TYPE_INT_ARGB;
            if (this.bitmap.indexed || this.bitmap.bitDepth < 8)
                return this.bitmap.bitDepth < 8 ? BufferedImage.TYPE_BYTE_BINARY : BufferedImage.TYPE_BYTE_INDEXED;
            if (this.bitmap.floating || this.bitmap.limits[0]<0) return BufferedImage.TYPE_CUSTOM;
            if (this.bitmap.bands===1 && this.bitmap.bitDepth===16) return BufferedImage.TYPE_USHORT_GRAY;
            if (this.bitmap.bitDepth!==8 || this.bitmap.bands===2) return BufferedImage.TYPE_CUSTOM;
            if (this.bitmap.bands===1) return BufferedImage.TYPE_BYTE_GRAY;
            return this.bitmap.alpha ? BufferedImage.TYPE_4BYTE_ABGR : BufferedImage.TYPE_3BYTE_BGR;
        }
        checkPixel(x,y) {
            if (x<0 || y<0 || x>=this.width || y>=this.height)
                throw new RangeError("ArrayIndexOutOfBoundsException: pixel outside image");
        }
        transferRGB(x,y,w,h,buf,offset,pitch,write) {
            x|=0; y|=0; w|=0; h|=0; offset|=0; pitch|=0;
            if (buf==null && !write) buf=new Int32Array(offset+h*pitch);
            if (buf==null) throw new TypeError("NullPointerException");
            if (w<=0 || h<=0) return write?undefined:buf;
            this.checkPixel(x,y);
            this.checkPixel(x+w-1,y+h-1);
            const data=buf instanceof Int32Array?buf:Int32Array.from(buf);
            const error=__rgbTransfer(!this.bitmap,this.bitmap?this.bitmap.handle():this.handle(),
                [x,y,w,h],offset,pitch,data,write);
            if (error) throw new RangeError(error);
            if (write) {
                if (this.bitmap) this.rasterChanged();
                else this.changed(x,y,w,h);
            } else {
                if (data!==buf) for (let j=0;j<h;j++) {
                    const start=offset+j*pitch;
                    for (let i=start;i<start+w;i++) buf[i]=data[i];
                }
                return buf;
            }
        }
        getRGB(x,y,w,h,buf,offset,pitch) {
            if (arguments.length===7) return this.transferRGB(x,y,w,h,buf,offset,pitch,false);
            x|=0; y|=0;
            this.checkPixel(x,y);
            if (this.bitmap) return call("bitmapRGB",this.bitmap.handle(),x,y);
            return call("imagePixel",this.handle(),x,y);
        }
        setRGB(x,y,c,h,buf,offset,pitch) {
            if (arguments.length===7) return this.transferRGB(x,y,c,h,buf,offset,pitch,true);
            x|=0; y|=0;
            this.checkPixel(x,y);
            if (this.bitmap) {
                call("bitmapSetPixel",this.bitmap.handle(),[x,y,c|0]);
                this.rasterChanged();
            } else {
                call("imageSetPixel",this.handle(),[x,y,c|0]);
                this.changed(x,y,1,1);
            }
        }
        getRaster() {
            const image=this;
            function transfer(x,y,w,h,band,buf,write) {
                const b=image.snapshot();
                x|=0; y|=0; w|=0; h|=0;
                if (x<0 || y<0 || w<0 || h<0 || x+w>b.width || y+h>b.height ||
                    (band!=null && (band<0 || band>=b.bands)))
                    throw new RangeError("Invalid sample bounds or band");
                const size=w*h*(band==null ? b.bands : 1);
                if (buf==null && !write) buf=new Int32Array(size);
                if (buf==null || buf.length<size) throw new RangeError("Invalid sample buffer");
                const native=buf instanceof Int32Array || buf instanceof Float32Array || buf instanceof Float64Array;
                const data=native ? buf : write ? Float64Array.from(buf) : new Int32Array(size);
                const error=__rasterTransfer(b.handle(),[x,y,w,h],band,data,write);
                if (error) throw new RangeError(error);
                if (!write) {
                    if (!native) for (let i=0;i<size;i++) buf[i]=data[i];
                    return buf;
                }
                if (size) image.rasterChanged();
            }
            return {
                getNumBands: () => image.snapshot().bands,
                getSampleModel: () => image.getSampleModel(),
                getTransferType: () => image.getSampleModel().getTransferType(),
                getWidth: () => image.width, getHeight: () => image.height,
                getMinX: () => 0, getMinY: () => 0,
                getBounds: () => new heightMaps.Rectangle(0,0,image.width,image.height),
                getSample(x,y,band) { return this.getSamples(x,y,1,1,band,null)[0]; },
                getSampleDouble(x,y,band) { return this.getSamples(x,y,1,1,band,new Float64Array(1))[0]; },
                getSampleFloat(x,y,band) { return this.getSamples(x,y,1,1,band,new Float32Array(1))[0]; },
                setSample(x,y,band,n) { this.setSamples(x,y,1,1,band,[n]); },
                getSamples(x,y,w,h,band,buf) { return transfer(x,y,w,h,band|0,buf,false); },
                setSamples(x,y,w,h,band,buf) { transfer(x,y,w,h,band|0,buf,true); },
                getPixel(x,y,buf) { return transfer(x,y,1,1,null,buf,false); },
                setPixel(x,y,buf) { transfer(x,y,1,1,null,buf,true); },
                getPixels(x,y,w,h,buf) { return transfer(x,y,w,h,null,buf,false); },
                setPixels(x,y,w,h,buf) { transfer(x,y,w,h,null,buf,true); }
            };
        }
        createGraphics() { return new Graphics2D(this); }
        getGraphics() { return this.createGraphics(); }
    }
    Object.assign(BufferedImage,{TYPE_CUSTOM:0,TYPE_INT_RGB:1,TYPE_INT_ARGB:2,TYPE_INT_BGR:4,TYPE_3BYTE_BGR:5,TYPE_4BYTE_ABGR:6,TYPE_BYTE_GRAY:10,TYPE_USHORT_GRAY:11,TYPE_BYTE_BINARY:12,TYPE_BYTE_INDEXED:13});
    const RenderingHints = {
        KEY_INTERPOLATION:"interpolation", VALUE_INTERPOLATION_BILINEAR:"bilinear", VALUE_INTERPOLATION_BICUBIC:"bicubic",
        VALUE_INTERPOLATION_NEAREST_NEIGHBOR:"nearest", KEY_RENDERING:"rendering", VALUE_RENDER_QUALITY:"quality"
    };
    class Graphics2D {
        constructor(image) { this.image = image; this.hints = {}; this.color = new Color(255,255,255); }
        setColor(color) { this.color = color; }
        getColor() { return this.color; }
        setRenderingHint(key,value) { this.hints[key] = value; }
        getRenderingHint(key) { return this.hints[key] ?? null; }
        fillRect(x,y,w,h) {
            if (!this.image) return;
            call("imageDraw",this.image.handle(),null,[x,y,w,h],this.color.getRGB(),false);
            this.image.changed(x,y,w,h);
        }
        drawImage(source,x,y,w,h) {
            if (!this.image) return false;
            if (arguments.length === 4) { w = source.width; h = source.height; }
            call("imageDraw",this.image.handle(),source.handle(),[x,y,w,h],0,this.hints.interpolation ?? "nearest");
            this.image.changed(x,y,w,h);
            return true;
        }
        dispose() { this.image = null; }
    }
    const ImageIO = {
        read(file) {
            const bitmap=loadBitmap(String(file));
            return bitmap==null ? null : BufferedImage.fromBitmap(bitmap);
        },
        write(image,format,file) {
            if (String(format).toLowerCase() !== "png") return false;
            return image.bitmap ? call("writeBitmap",image.bitmap.handle(),String(file)) : call("writePng",image.handle(),String(file));
        }
    };
    class CustomBiome {
        constructor(name,id,colour=CustomBiome.pickColour(id)) {
            this.setName(name);
            this.setId(id);
            this.setColour(colour);
            this.pattern=null;
        }
        static pickColour(id) {
            const component=[0,128,192,255];
            return component[id&3]<<16 | component[(id>>2)&3]<<8 | component[(id>>4)&3];
        }
        getName() { return this.name; }
        setName(name) {
            if (name==null) throw new TypeError("name");
            this.name=String(name);
        }
        getId() { return this.id; }
        setId(id) {
            id=Number(id)|0;
            if (id<40) throw new RangeError("Invalid custom biome ID");
            this.id=id;
        }
        getColour() { return this.colour; }
        setColour(colour) { this.colour=Number(colour)|0; }
        getPattern() { return this.pattern; }
        setPattern(pattern) {
            if (pattern!=null && !(pattern instanceof BufferedImage)) throw new TypeError("Expected BufferedImage");
            this.pattern=pattern ?? null;
        }
        static restore([name,id,colour,pattern]) {
            // Deserialization does not run the public constructor's ID check.
            const biome=Object.assign(Object.create(CustomBiome.prototype),{name,id,colour,pattern:null});
            if (pattern) {
                const [width,height,index]=pattern;
                biome.pattern=BufferedImage.fromCanvas(width,height,index);
            }
            return biome;
        }
    }
    // Java copies the list on get and set, but its elements remain shared.
    // Compare canvas revisions as well as IDs to catch in-place pattern edits.
    const biomeSync=new WeakMap();
    function biomeSnapshot(biomes) {
        if (biomes==null) return {rows:null,key:"null"};
        const rows=Array.from(biomes,b=>[b.getId(),b.getName(),b.getColour(),b.getPattern()?.handle() ?? null]);
        const key=JSON.stringify([rows,Array.from(biomes,b=>b.getPattern()?.revision ?? 0)]);
        return {rows,key};
    }
    function bindBiomes(api,invoke) {
        let list,previous;
        function sync() {
            if (list===undefined) return;
            const {rows,key}=biomeSnapshot(list);
            if (key!==previous) {
                invoke("setCustomBiomes",rows);
                previous=key;
            }
        }
        biomeSync.set(api,sync);
        api.getCustomBiomes=()=>{
            if (list===undefined) {
                list=invoke("customBiomes")?.map(CustomBiome.restore) ?? null;
                previous=biomeSnapshot(list).key;
            }
            return list==null ? null : new ArrayList(list);
        };
        api.setCustomBiomes=values=>{
            list=values==null ? null : Array.from(values);
            sync();
        };
    }
    const worldBiomeSync=new WeakMap(), worldGeneratorSync=new WeakMap();
    class CustomBiomeManager {
        constructor() {
            this.biomes=new ArrayList();
            this.listeners=new ArrayList();
        }
        getCustomBiomes() { return this.biomes; }
        setCustomBiomes(values) {
            const old=Array.from(this.biomes);
            this.biomes.clear();
            this.biomes.addAll(values);
            for (const b of old) this.notify("customBiomeRemoved",b);
            for (const b of this.biomes) this.notify("customBiomeAdded",b);
        }
        clearCustomBiomes() { this.setCustomBiomes([]); }
        getNextId() {
            for (let id=40;id<256;id++) if (this.available(id)) return id;
            return -1;
        }
        available(id) {
            return !platformBindings.reservedBiomeIds.has(id) && !this.biomes.some(b=>b.getId()===id);
        }
        addCustomBiome(parent,biome) {
            if (!this.available(biome.getId())) return false;
            this.biomes.add(biome);
            this.notify("customBiomeAdded",biome);
            return true;
        }
        index(biome) {
            const i=this.biomes.findIndex(b=>b.getId()===biome.getId());
            if (i<0) throw new Error("There is no custom biome installed with ID "+biome.getId());
            return i;
        }
        editCustomBiome(biome) {
            this.index(biome);
            this.notify("customBiomeChanged",biome);
        }
        removeCustomBiome(biome) {
            this.biomes.remove(this.index(biome));
            this.notify("customBiomeRemoved",biome);
        }
        notify(event,b) { for (const listener of this.listeners) listener[event](b); }
        addListener(listener) {
            if (listener==null) throw new TypeError("listener");
            this.listeners.add(listener);
        }
        removeListener(listener) {
            if (listener==null) throw new TypeError("listener");
            this.listeners.remove(listener);
        }
        renderState() {
            const {rows,key}=biomeSnapshot(this.biomes);
            return {rows:rows.map(([id,,colour,image])=>[id,colour,image]),key};
        }
    }
    class HardcodedColourScheme {
        getColour(material) { return call("materialColour",material.name); }
    }
    class DefaultColourRamp {
        constructor(min,water,max) {
            this.water = water;
            this.land = [];
            this.sea = [];
            if (min < 0) this.sea.push([min,0,0,0x0000ff]);
            if (water > 0) this.sea.push([0,0x0000ff,water,0x00ffff]);
            const colours = [0x007f00,0x00ff00,0xffff00,0xff8000,0xff0000,0xffffff];
            const step = Math.fround((255-water)/5);
            if (water < 255) for (let i=0; i<5; i++)
                this.land.push([Math.fround(water+i*step),colours[i],i===4 ? 255 : Math.fround(water+(i+1)*step),colours[i+1]]);
            if (max > 256) this.land.push([Math.max(water,255),0xffffff,max,0x8000ff]);
        }
        getColour(n) {
            const ramp = Math.round(n) < this.water ? this.sea : this.land;
            const [start,a,end,b] = ramp.findLast(row => row[0] <= n) ?? ramp[0];
            if (n <= start) return a;
            if (n >= end) return b;
            const f = Math.fround(Math.cos(Math.fround((n-start)/(end-start))*Math.PI+Math.PI)/2+0.5);
            const channel = shift => Math.fround((1-f)*(a>>shift&255)+f*(b>>shift&255))|0;
            return channel(16)<<16 | channel(8)<<8 | channel(0);
        }
    }
    class TileRenderer {
        constructor(d,scheme,manager,zoom,transparent,ramp) {
            this.dimension = d;
            this.scheme = scheme;
            this.ramp = ramp;
            this.options = {zoom,transparent,contours:true,separation:10,hide:false,origin:"NORTHWEST"};
            this.manager=manager;
            const state=manager?.renderState();
            this.biomeKey=state?.key;
            flushPaints();
            this.paintRevision=paintRevision;
            this.handle=__lease(call("newRenderer",dimensionIds.get(d),state?.rows ?? [],customMaterials),2);
        }
        getPlatform() { return this.dimension.getWorld().getPlatform(); }
        getColourScheme() { return this.scheme; }
        getZoom() { return this.options.zoom; }
        setContourLines(enabled) { this.options.contours = !!enabled; }
        getContourSeparation() { return this.options.separation; }
        setContourSeparation(n) { this.options.separation = Number(n); }
        isHideAllLayers() { return this.options.hide; }
        setHideAllLayers(hide) { this.options.hide = !!hide; }
        getLightOrigin() { return this.options.origin; }
        setLightOrigin(origin) { this.options.origin = String(origin); }
        renderTile(tile,image,x,y) {
            const state=this.manager?.renderState();
            const changes=state?.key===this.biomeKey ? null : state.rows;
            flushPaints();
            call("renderTile",this.handle(),image.handle(),[tile.getX(),tile.getY(),x,y],this.options,changes,this.paintRevision!==paintRevision,dimensionIds.get(this.dimension));
            this.paintRevision=paintRevision;
            this.biomeKey=state?.key;
            const size=128>>-this.options.zoom;
            image.changed(x,y,size,size);
        }
    }
    TileRenderer.LightOrigin = Object.fromEntries(["NORTHWEST","NORTHEAST","SOUTHEAST","SOUTHWEST","ABOVE"].map(k => [k,k]));
    const heightMaps = __heightMaps(call,NoiseSettings,File,BufferedImage);
    delete globalThis.__heightMaps;
    const themes=__themes(call,Terrain,HashMap,ArrayList,wrapLayer,dimensionIds,newTile,heightMaps,
        {GroundCoverLayer,MixedMaterial,Material,Color,worldObjects,Anchor,applyCompiledTheme,lavaLayer:()=>builtins.get("FloodWithLava")});
    delete globalThis.__themes;
    const platformBindings=__platformBindings(call,enumType,GameType,Role,AttributeKey,readOnlyList,fixedSet,fixedMap,File);
    delete globalThis.__platformBindings;
    const {platforms,Platform,DefaultPlugin,Capability,Constants}=platformBindings;
    const generators=__generatorBindings(call,enumType,ArrayList,HashMap,platformBindings);
    delete globalThis.__generatorBindings;
    Configuration.ADVANCED_SETTING_PREFIX="org.pepsoft.worldpainter";
    Configuration.DEFAULT_PLATFORM=platforms[platforms.length-1];
    activeConfiguration=Configuration.load() ?? new Configuration();
    const entities=__entityBindings(call,HashMap,ArrayList,readOnlyList);
    uuidClass=entities.classes.get("java.util.UUID");
    delete globalThis.__entityBindings;
    Object.assign(World2,{BorderSettings,Warning:generators.Warning,DEFAULT_OCEAN_SEED:27594263n});
    Object.assign(Dimension,{Anchor,Role,Listener:events.DimensionListener,TileVisitor,TileVisitationBuilder,Border:DimensionBorder,LayerAnchor:DimensionLayerAnchor,WallType});
    const types = new Map([
        ...scriptTypes,
        ...entities.classes,
        ["org.pepsoft.minecraft.Constants",platformBindings.minecraft],
        ["org.pepsoft.worldpainter.GameType", GameType],
        ["org.pepsoft.worldpainter.World2", World2],
        ["org.pepsoft.worldpainter.World2$BorderSettings", BorderSettings],
        ["org.pepsoft.worldpainter.Dimension", Dimension],
        ["org.pepsoft.worldpainter.DimensionSnapshot", DimensionSnapshot],
        ["org.pepsoft.worldpainter.TileSnapshot", TileSnapshot],
        ["org.pepsoft.worldpainter.Dimension$Border",DimensionBorder],
        ["org.pepsoft.worldpainter.Dimension$WallType",WallType],
        ["org.pepsoft.worldpainter.Dimension$LayerAnchor",DimensionLayerAnchor],
        ["org.pepsoft.worldpainter.Dimension$Anchor", Anchor],
        ["org.pepsoft.worldpainter.Dimension$Role", Role],
        ["java.awt.image.BufferedImage", BufferedImage],
        ["javax.imageio.ImageIO", ImageIO],
        ["java.awt.RenderingHints", RenderingHints],
        ["org.pepsoft.worldpainter.TileRenderer",TileRenderer],
        ["org.pepsoft.worldpainter.TileRenderer$LightOrigin",TileRenderer.LightOrigin],
        ["org.pepsoft.worldpainter.colourschemes.HardcodedColourScheme",HardcodedColourScheme],
        ["org.pepsoft.worldpainter.ramps.DefaultColourRamp",DefaultColourRamp],
        ["org.pepsoft.worldpainter.biomeschemes.CustomBiome",CustomBiome],
        ["org.pepsoft.worldpainter.biomeschemes.CustomBiomeManager",CustomBiomeManager],
        ["org.pepsoft.worldpainter.operations.Filter", Filter],
        ["org.pepsoft.worldpainter.panels.DefaultFilter", DefaultFilter],
        ["org.pepsoft.worldpainter.panels.DefaultFilter$Builder", FilterBuilder],
        ["org.pepsoft.worldpainter.panels.DefaultFilter$Condition", Condition],
        ["org.pepsoft.worldpainter.panels.DefaultFilter$LevelType", LevelType],
        ["org.pepsoft.worldpainter.panels.DefaultFilter$LayerValue", LayerValue],
        ["org.pepsoft.worldpainter.panels.TerrainOrLayerFilter", TerrainOrLayerFilter],
        ["org.pepsoft.worldpainter.panels.TerrainOrLayerFilter$ObjectType", ObjectType],
        ["org.pepsoft.worldpainter.panels.OnlyOnTerrainOrLayerFilter", OnlyOnTerrainOrLayerFilter],
        ["org.pepsoft.worldpainter.panels.ExceptOnTerrainOrLayerFilter", ExceptOnTerrainOrLayerFilter],
        ["org.pepsoft.worldpainter.panels.CombinedFilter", CombinedFilter],
        ["org.pepsoft.worldpainter.layers.exporters.ResourcesExporter$ResourcesExporterSettings", ResourceSettings],
        ["java.util.ArrayList", ArrayList],
        ["java.util.HashMap", HashMap],
        ["java.util.Properties", Properties],
        ["java.util.LinkedHashMap", HashMap],
        ["org.pepsoft.worldpainter.layers.Layer",Layer],
        ["org.pepsoft.worldpainter.layers.TreeLayer",TreeLayer],
        ["org.pepsoft.worldpainter.layers.Layer$DataSize", LayerDataSize],
        ["org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer",GroundCoverLayer],
        ["org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer$LayerAnchor", LayerAnchor],
        ["org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer$EdgeShape", EdgeShape],
        ["javax.vecmath.Point3i", Point3i],
        ["java.lang.Integer", Integer],
        ["java.lang.Float",JavaFloat],
        ["org.pepsoft.worldpainter.layers.CustomLayer",CustomLayer],
        ["org.pepsoft.worldpainter.layers.renderers.PaintRenderer",PaintRenderer],
        ["org.pepsoft.worldpainter.layers.CliffCarver",CliffCarver],
        ["org.pepsoft.worldpainter.layers.CustomAnnotationLayer",CustomAnnotationLayer],
        ["org.pepsoft.worldpainter.layers.pockets.UndergroundPocketsLayer",UndergroundPocketsLayer],
        ["org.pepsoft.worldpainter.layers.CombinedLayer",CombinedLayer],
        ["org.pepsoft.worldpainter.exporting.ExportSettings", ExportSettings],
        ["org.pepsoft.worldpainter.exporting.BlockBasedExportSettings", BlockBasedExportSettings],
        ["org.pepsoft.worldpainter.platforms.JavaExportSettings$FloatMode", JavaExportSettings.FloatMode],
        ["org.pepsoft.worldpainter.platforms.JavaExportSettings", JavaExportSettings],
        ["org.pepsoft.worldpainter.objects.WPObject", WPObject],
        ["org.pepsoft.worldpainter.objects.GenericObject",GenericObject],
        ["org.pepsoft.util.AttributeKey", AttributeKey],
        ["org.pepsoft.worldpainter.layers.Bo2Layer", Bo2Layer],
        ["org.pepsoft.worldpainter.layers.bo2.Bo2ObjectProvider",Bo2ObjectProvider],
        ["org.pepsoft.worldpainter.layers.bo2.Bo2ObjectTube", Bo2ObjectTube],
        ["org.pepsoft.worldpainter.layers.bo2.Schematic", Schematic],
        ["org.pepsoft.worldpainter.layers.bo2.Bo2Object", Bo2Object],
        ["org.pepsoft.worldpainter.layers.bo2.Bo3Object", Bo3Object],
        ["org.pepsoft.worldpainter.layers.bo2.Schem", Schem],
        ["org.pepsoft.worldpainter.layers.bo2.Structure", Structure],
        ["org.pepsoft.worldpainter.plugins.CustomObjectManager", CustomObjectManager],
        ["org.pepsoft.worldpainter.plugins.CustomObjectManager$UniversalFileFilter", UniversalFileFilter],
        ["org.pepsoft.worldpainter.plugins.CustomObjectProvider", CustomObjectProvider],
        ["org.pepsoft.worldpainter.DefaultCustomObjectProvider", DefaultCustomObjectProvider],
        ["org.pepsoft.worldpainter.Terrain", Terrain],
        ["org.pepsoft.worldpainter.util.MaterialUtils",MaterialUtils],
        ["org.pepsoft.worldpainter.CustomTerrainHelper",CustomTerrainHelper],
        ["org.pepsoft.worldpainter.MissingCustomTerrainException",MissingCustomTerrainException],
        ["org.pepsoft.worldpainter.Tile", Tile],
        ["org.pepsoft.worldpainter.Tile$Listener",events.TileListener],
        ["org.pepsoft.worldpainter.Dimension$Listener",events.DimensionListener],
        ["org.pepsoft.worldpainter.Dimension$TileVisitor",TileVisitor],
        ["org.pepsoft.worldpainter.Dimension$TileVisitationBuilder",TileVisitationBuilder],
        ["org.pepsoft.worldpainter.CoordinateTransform", CoordinateTransform],
        ["org.pepsoft.worldpainter.Translation", Translation],
        ["java.awt.Point",Point],
        ["org.mcearthmaps.ForestFloor", {
            apply(d, ...args) { d.forestFloor(...args); },
            objects() { return new ArrayList(call("forestObjects").map(item=>Model.from(...item))); }
        }],
        ["java.awt.Color", Color],
        ["java.util.Arrays",{asList}],
        ["java.util.HashSet",HashSet],
        ["java.util.LinkedHashSet",LinkedHashSet],
        ["java.util.Set",{of:fixedSet,copyOf:values => fixedSet(...new LinkedHashSet(values))}],
        ["java.util.List",{of:(...items) => readOnlyList(items),copyOf:readOnlyList}],
        ["java.util.Map",{of:fixedMap,copyOf:source => fixedMap(...Array.from(source).flat())}],
        ["java.util.Collections",{unmodifiableList:items=>listView(items),emptySet:() => fixedSet(),singleton:v => fixedSet(v),
            emptyList:() => readOnlyList([]),singletonList:v => readOnlyList([v]),
            emptyMap:() => fixedMap(),singletonMap:(k,v) => fixedMap(k,v)}],
        ["java.util.EnumSet",EnumSet],
        ["org.pepsoft.worldpainter.history.HistoryEntry",HistoryEntry],
        ["org.pepsoft.worldpainter.exporting.WorldExportSettings",WorldExportSettings],
        ["org.pepsoft.worldpainter.exporting.WorldExportSettings$Step",ExportStep],
        ["org.pepsoft.minecraft.Material", Material],
        ["org.pepsoft.minecraft.Direction", Direction],
        [RotatedObject.getName(), RotatedObject],
        [MirroredObject.getName(), MirroredObject],
        [SkewedObject.getName(), SkewedObject],
        ["org.pepsoft.worldpainter.NoiseSettings",NoiseSettings],
        ["org.pepsoft.worldpainter.MixedMaterial$Row",MaterialRow],
        ["org.pepsoft.worldpainter.MixedMaterial", MixedMaterial],
        ["org.pepsoft.worldpainter.MixedMaterialManager",MixedMaterialManager],
        ["org.pepsoft.worldpainter.MixedMaterial$Mode", MaterialMode],
        ["org.pepsoft.worldpainter.layers.plants.Plant", Plant],
        ["org.pepsoft.worldpainter.layers.plants.Category", PlantCategory],
        ["org.pepsoft.worldpainter.layers.plants.Plants", Plants],
        ["org.pepsoft.worldpainter.layers.plants.PlantLayer", PlantLayer],
        ["org.pepsoft.worldpainter.layers.plants.PlantLayer$PlantSettings", PlantSettings],
        ["java.io.File", File],
        ["java.nio.file.Files",Files],
        ["java.nio.file.Path",Path],
        ["java.nio.file.Paths",Paths],
        ["java.lang.System", System],
        ["org.pepsoft.worldpainter.Configuration", Configuration],
        // The native exporter constructs its per-seed mesa palette synchronously.
        ["org.mcearthmaps.WorldPainterSupport", {treeSlopeFilter(directory, x, y) {
            const image = loadBitmap(directory + "/tree_slope_allowed.tif");
            if (!image) throw new Error("Unrecognised tree slope mask");
            return new MaskFilter(image, Number(x), Number(y));
        }, finish(d, ...args) {
            d.finish(...args);
        }, seed(d) {
            if (d.getSeed() !== 326n) throw new Error("Unexpected terrain seed");
            d.setMinecraftSeed(326);
            this.prepareExport(d);
        }, orderedFixups(source) {
            return new FixupMap(source);
        }, initializeTerrain(platform,seed) {
            Terrain.MESA.getMaterial(platform,seed,0,0,0,0);
        }, prepareExport(d) {
            if (!d) throw new Error("Missing export dimension");
            this.initializeTerrain(d.getWorld().getPlatform(),d.getSeed());
            mcemExports.add(d.getWorld());
        }}]
    ]);
    colorModels.register(types);
    const builtins=new Map();
    for (const [name,{constants,...metadata}] of Object.entries(platformBindings.layers)) {
        const base=["PineForest","DeciduousForest","SwampLand","Jungle"].includes(name)?TreeLayer:Layer;
        const type=class extends base {};
        Object.defineProperty(type,"name",{value:name});
        const layer=wrapLayer({...call("getLayer",name==="NotPresentBlock" ? name : metadata.name,null),...metadata});
        Object.setPrototypeOf(layer,type.prototype);
        Object.assign(type,constants);
        type.INSTANCE=layer;
        builtins.set(name,layer);
        const pkg=name.startsWith("Selection") ? "selection." : "layers.";
        types.set("org.pepsoft.worldpainter."+pkg+name,type);
    }
    const tunnels=__tunnelBindings({call,enumType,ScalarLayer,CustomLayer,CombinedLayer,UndergroundPocketsLayer,
        wrapLayer,mixedMaterial,NoiseSettings,ArrayList,Anchor,Role,Capability,heightMaps,dimensionIds,builtins,types,undo});
    scalarTypes.TunnelLayer=tunnels.TunnelLayer;
    delete globalThis.__tunnelBindings;
    const annotations=types.get("org.pepsoft.worldpainter.layers.Annotations");
    function annotationIndex(value) {
        const n=value|0;
        if (n<1 || n>15) throw new RangeError("Annotation value outside 1..15");
        return n<8 ? n-1 : n;
    }
    annotations.getColour=(value,scheme)=>scheme.getColour(Material.WOOLS[annotationIndex(value)]);
    annotations.getColourName=value=>platformBindings.minecraft.COLOUR_NAMES[annotationIndex(value)];
    const populate=builtins.get("Populate");
    DefaultPlugin.prototype.getProperties=function() {
        return new Properties([["name",this.getName()],["version",this.getVersion()]]);
    };
    DefaultPlugin.prototype.getLayers=function() {
        return new ArrayList(platformBindings.defaultLayers.map(name=>builtins.get(name)));
    };
    class LayerManager {
        static getInstance() { return layerManager; }
        constructor() {
            this.layers=readOnlyList(platformBindings.defaultLayers.map(name=>builtins.get(name)));
            this.byName=new Map(this.layers.map(layer=>[layer.getName(),layer]));
        }
        getLayers() { return this.layers; }
        getLayer(name) { return this.byName.get(name) ?? null; }
    }
    const layerManager=new LayerManager();
    types.set("org.pepsoft.worldpainter.layers.LayerManager",LayerManager);
    const exporterPackage="org.pepsoft.worldpainter.layers.exporters.";
    types.set(exporterPackage+"ExporterSettings",ExporterSettings);
    types.set(exporterPackage+"CaveSettings",CaveSettings);
    function nestedExporter(outer,inner,type) {
        const key=exporterPackage+outer;
        if (!types.has(key)) types.set(key,{});
        types.get(key)[inner]=type;
        types.set(key+"$"+inner,type);
    }
    nestedExporter("AbstractCavesExporter","CaveDecorationSettings",CaveDecorationSettings);
    types.set(exporterPackage+"AbstractCavesExporter$CaveDecorationSettings$Decoration",Decoration);
    function registerSettings(name,outer,inner,type) {
        const layer=types.get("org.pepsoft.worldpainter.layers."+name).INSTANCE;
        nestedExporter(outer,inner,type);
        settingTypes.set(layer.getName(),{layer,type});
        return layer;
    }
    registerSettings("Resources","ResourcesExporter","ResourcesExporterSettings",ResourceSettings);
    registerSettings("Frost","FrostExporter","FrostSettings",FrostSettings);
    registerSettings("River","RiverExporter","RiverSettings",RiverSettings);
    registerSettings("Annotations","AnnotationsExporter","AnnotationsSettings",AnnotationsSettings);
    for (const name of ["Caves","Caverns","Chasms"]) {
        class Settings extends CaveSettings { constructor() { super(name); } }
        fields(Settings,[name.toLowerCase()+"EverywhereLevel"]);
        if (name!=="Caves") fields(Settings,["glassCeiling"]);
        registerSettings(name,name+"Exporter",name+"Settings",Settings);
    }
    for (const name of ["PineForest","DeciduousForest","SwampLand","Jungle"]) {
        const layer=registerSettings(name,"TreesExporter","TreeLayerSettings",TreeLayerSettings);
        const defaults=call("treeDefaults",layer.getName());
        treeDefaults.set(layer,defaults);
        for (const key of Object.keys(defaults)) if (key!=="minimumLevel")
            layer["getDefault"+key[0].toUpperCase()+key.slice(1)]=()=>defaults[key];
    }
    platformBindings.register(types);
    undo.register(types);
    inputs.register(types);
    const projectIO=__projectIO({call,types,File,Files,enumType,HashMap,World2,worlds,syncWorld,savedHistory,customMaterials,wrapWorld});
    delete globalThis.__projectIO;
    const beans=__propertyBindings({File,ArrayList,HashSet,types});
    delete globalThis.__propertyBindings;
    attributes.register(types,{equal:beans.equal,ArrayList,HashSet,HashMap,File,Point,JavaFloat});
    __brushBindings(types,enumType,heightMaps.Rectangle);
    delete globalThis.__brushBindings;
    generators.register(types);
    heightMaps.register(types);
    __geometryBindings(types,Point,ArrayList);
    delete globalThis.__geometryBindings;
    themes.register(types);
    __scalingBindings({types,call,Dimension,Tile,Point,HashSet,HashMap,dimensionIds,detach,coordinates,readOnlySnapshot,bindViewRanges,bindViewBiomes,TileVisitationBuilder,Rectangle:heightMaps.Rectangle});
    delete globalThis.__scalingBindings;
    __flatteningBindings({types,call,Tile,Point,HashSet,HashMap,ArrayList,dimensionIds,coordinates,readOnlySnapshot,terrainSet,builtins});
    delete globalThis.__flatteningBindings;
    const garden=__gardenBindings({types,call,Dimension,Tile,Point3i,builtins,HashSet,ArrayList,events,undo,dimensionIds});
    delete globalThis.__gardenBindings;
    __materialBindings({call,types,enumType,Material,Direction,Integer,fixedMap});
    delete globalThis.__materialBindings;
    __objectExporterBindings({types,enumType,Material,WPObject,Capability});
    delete globalThis.__objectExporterBindings;
    __layerExporterBindings({types,enumType,fixedSet,EnumSet,Material,platformBindings,builtins,stateMaterial,JavaExportSettings});
    delete globalThis.__layerExporterBindings;
    const volumes=__volumeBindings({types,Point3i,Rectangle:heightMaps.Rectangle,Material,WPObject,Model,Plant,MinecraftCoords});
    delete globalThis.__volumeBindings;
    const exportWorldOperation=__exporterBindings({call,types,enumType,HashMap,fixedSet,wrapLayer,File,worlds,syncWorld,
        WorldExportSettings,JavaExportSettings,HistoryEntry,System,Configuration,mcemExports,ScriptException,bundled:platformBindings.bundled});
    delete globalThis.__exporterBindings;
    __heightImporter({call,types,heightMaps,themes,Configuration,World2,Dimension,Anchor,Role,HistoryEntry,
        Terrain,Point,FrostSettings,builtins,dimensionIds,events,undo});
    delete globalThis.__heightImporter;
    const arrayTypes = new Map(Object.entries({
        "byte[]":Int8Array,"short[]":Int16Array,"int[]":Int32Array,"long[]":BigInt64Array,
        "float[]":Float32Array,"double[]":Float64Array,"char[]":Uint16Array
    }));
    function arrayType(name) {
        if (!arrayTypes.has(name)) {
            const component = name.slice(0,-2);
            if (component.endsWith("[]")) arrayType(component);
            else if (!types.has(component) && !["boolean","java.lang.Object","java.lang.String"].includes(component))
                throw new Error("Unknown array component "+component);
            const isBoolean = component === "boolean";
            arrayTypes.set(name,class extends Array {
                constructor(n=0) { super(n); this.fill(isBoolean ? false : null); }
                static get class() { return this; }
                static getName() {
                    if (component.endsWith("[]")) return "["+arrayDescriptor(component);
                    return isBoolean?"[Z":"[L"+component+";";
                }
                static getComponentType() {
                    if (component.endsWith("[]")) return arrayType(component);
                    return isBoolean?"boolean":types.get(component) ?? Object;
                }
                static isArray() { return true; }
                static isInstance(v) { return v instanceof this; }
                getClass() { return this.constructor; }
                clone() { return this.constructor.from(this); }
                static get [Symbol.species]() { return Array; }
            });
        }
        return arrayTypes.get(name);
    }
    for (const [name,type] of types) {
        if (type===Layer || type?.prototype instanceof Layer || type===Filter ||
            type?.prototype instanceof Filter || type===FilterBuilder || type===LayerValue || type===CustomTerrainHelper || type===MaterialUtils ||
            type===CustomObjectManager || type===UniversalFileFilter || type===CustomObjectProvider || type===DefaultCustomObjectProvider) {
            Object.defineProperties(type,{
                getName:{value:()=>name},
                getSimpleName:{value:()=>name.split(/[.$]/).pop()},
                isInstance:{value:value=>value instanceof type},
                isAssignableFrom:{value:other=>type===other || other?.prototype instanceof type}
            });
        }
        if (typeof type === "function" && !Object.hasOwn(type,"class")) Object.defineProperty(type,"class",{value:type});
    }
    function arrayDescriptor(name) {
        const descriptor={"byte[]":"B","short[]":"S","int[]":"I","long[]":"J","float[]":"F","double[]":"D","char[]":"C"};
        return descriptor[name]?"["+descriptor[name]:arrayType(name).getName();
    }
    const Strings=arrayType("java.lang.String[]");
    globalThis.argv=Strings.from(argv);
    globalThis.arguments=Strings.from(globalThis.arguments);
    const arrayLength=value=>{
        if (!Array.isArray(value) && !ArrayBuffer.isView(value)) throw new TypeError("Expected an array");
        return value.length;
    };
    const checkIndex=(array,i)=>{
        if (!Number.isInteger(i) || i<0 || i>=arrayLength(array)) throw new RangeError("ArrayIndexOutOfBoundsException");
    };
    types.set("java.lang.reflect.Array",{
        newInstance(type,...dimensions) {
            if (dimensions.length===1 && typeof dimensions[0]==="object") dimensions=Array.from(dimensions[0]);
            if (!dimensions.length || dimensions.length>255) throw new RangeError("Invalid array rank");
            if (dimensions.some(n=>!Number.isInteger(n) || n<0)) throw new RangeError("NegativeArraySizeException");
            const component=typeof type==="string"?type:
                Array.from(types).find(([,cls])=>type===cls)?.[0] ??
                Array.from(arrayTypes).find(([,cls])=>type===cls)?.[0];
            if (!component) throw new TypeError("Unsupported array type "+type);
            function create(i) {
                const cls=arrayType(component+"[]".repeat(dimensions.length-i));
                const result=new cls(dimensions[i]);
                if (i+1<dimensions.length) for (let j=0;j<result.length;j++) result[j]=create(i+1);
                return result;
            }
            return create(0);
        },
        getLength:arrayLength,
        get(a,i) { checkIndex(a,i); return a[i]; },
        set(a,i,v) { checkIndex(a,i); a[i]=v; }
    });
    System.arraycopy=(source,start,target,dest,length)=>{
        const n=arrayLength(source),m=arrayLength(target);
        if (start<0 || dest<0 || length<0 || start+length>n || dest+length>m)
            throw new RangeError("ArrayIndexOutOfBoundsException");
        if ((ArrayBuffer.isView(source) || ArrayBuffer.isView(target)) && source.constructor!==target.constructor)
            throw new TypeError("ArrayStoreException");
        if (ArrayBuffer.isView(source)) target.set(source.subarray(start,start+length),dest);
        else if (source===target) target.copyWithin(dest,start,start+length);
        else for (let i=0;i<length;i++) target[dest+i]=source[start+i];
    };
    globalThis.java={lang:{System},io:{File}};
    // Nashorn exposes registered classes by fully qualified package paths too.
    for (const [name,type] of types) {
        const path = name.split(".");
        const key = path.pop();
        let parent = globalThis;
        for (const part of path) parent = (parent[part] ??= {});
        parent[key] = type;
    }
    globalThis.Java = {from: values => Array.from(values),
        extend(base,methods={}) {
            if (base!==heightMaps.AbstractHeightMap && base!==Filter) throw new TypeError("Unsupported Java.extend base");
            class Adapter extends base {
                constructor(...args) {
                    const overrides=typeof args.at(-1)==="object" ? args.pop() : null;
                    super(...args);
                    if (overrides) Object.assign(this,overrides);
                }
            }
            Object.assign(Adapter.prototype,methods);
            return Adapter;
        },
        to(values,type="java.lang.Object[]") {
            const target = typeof type === "string" ? arrayType(type) : type;
            return target === BigInt64Array ? target.from(values,BigInt) : target.from(values);
        },
        type(name) {
        if (name.endsWith("[]")) return arrayType(name);
        if (!types.has(name)) throw new Error("No native binding for " + name);
        return types.get(name);
    }};
    // ScriptingTool checks its original context even if the script rebinds wp.
    return wp.checkGoCalled.bind(wp,null);
})();
