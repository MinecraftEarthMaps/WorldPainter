// SPDX-License-Identifier: GPL-3.0-or-later
// Share one Platform instance across DefaultPlugin, world getters and GetPlatformOp.
globalThis.__platformBindings = function(call,enumType,GameType,Role,AttributeKey,readOnlyList,fixedSet,fixedMap,File) {
    // Parse in declaration order so Generator.ordinal() matches Java.
    const catalog=JSON.parse(call("platformCatalog"));
    const bundled=__mcemBuild != null;
    if (bundled) {
        catalog.build=__mcemBuild;
        const last=catalog.platforms.findIndex(p=>p.symbol==="JAVA_ANVIL_1_20_5");
        catalog.platforms.length=last+1;
        const latest=catalog.platforms[last];
        latest.displayName="Minecraft 1.20.5 or later";
        delete latest.attributes["org.pepsoft.latestDataVersion"];
        delete catalog.constants.V_26_1;
        delete catalog.minecraft.DATA_VERSION_MC_1_21_11;
        delete catalog.minecraft.DATA_VERSION_MC_26_1;
    }
    delete globalThis.__mcemBuild;
    function hash(text) {
        let result=0;
        for (let i=0;i<text.length;i++) result=(31*result+text.charCodeAt(i))|0;
        return result;
    }
    class Version {
        constructor(...args) {
            const last=args[args.length-1];
            this.extension=typeof last==="string" || last===null ? args.pop() : null;
            const parts=Array.isArray(args[0]) || ArrayBuffer.isView(args[0]) ? Array.from(args[0]) : args;
            if (parts.some(n=>!Number.isInteger(n) || n<0 || n>2147483647)) throw new Error("Invalid version number");
            this.parts=Object.freeze(parts);
            Object.freeze(this);
        }
        static parse(text) {
            const i=text.indexOf("-");
            const parts=(i<0 ? text : text.slice(0,i)).split(".");
            if (parts.some(p=>!/^\+?\d+$/.test(p))) throw new Error("Invalid version "+text);
            return new Version(parts.map(Number),i<0 ? null : text.slice(i+1));
        }
        getParts() { return Int32Array.from(this.parts); }
        getExtension() { return this.extension; }
        isAtLeast(other) { return this.compareTo(other)>=0; }
        compareTo(other) {
            for (let i=0;i<Math.max(this.parts.length,other.parts.length);i++) {
                const diff=(this.parts[i] ?? 0)-(other.parts[i] ?? 0);
                if (diff) return Math.sign(diff);
            }
            const a=this.extension,b=other.extension;
            if (a===b) return 0;
            if (a===null || b===null) return a===null ? 1 : -1;
            for (let i=0;i<Math.min(a.length,b.length);i++) {
                const diff=a.charCodeAt(i)-b.charCodeAt(i);
                if (diff) return diff;
            }
            return a.length-b.length;
        }
        equals(other) {
            return other instanceof Version && this.extension===other.extension &&
                this.parts.length===other.parts.length && this.parts.every((n,i)=>n===other.parts[i]);
        }
        hashCode() {
            const parts=this.parts.reduce((v,n)=>(31*v+n)|0,1);
            return (41*(41*7+parts)+hash(this.extension ?? ""))|0;
        }
        toString() { return this.parts.join(".")+(this.extension==null ? "" : "-"+this.extension); }
    }
    const Constants=catalog.constants;
    for (const key of Object.keys(Constants)) if (/^V_\d/.test(key)) Constants[key]=Version.parse(Constants[key]);
    const Generator=enumType(Object.keys(catalog.generators),name=>({getDisplayName:()=>catalog.generators[name]}));
    const Capability=enumType(catalog.capabilities);
    class DefaultPlugin {
        getName() { return "Default"; }
        getVersion() { return __version; }
        getUUIDs() { return null; }
        getMinimumWorldPainterVersion() { return null; }
        init() {}
    }
    Object.assign(DefaultPlugin,{
        ATTRIBUTE_EXPORT_DATA_VERSION:new AttributeKey("org.pepsoft.exportDataVersion"),
        ATTRIBUTE_LATEST_DATA_VERSION:new AttributeKey("org.pepsoft.latestDataVersion"),
        ATTRIBUTE_MC_VERSION:new AttributeKey("org.pepsoft.minecraftVersion",Constants.V_1_12_2)
    });
    class Platform {
        constructor(row) {
            const {symbol,attributes,...fields}=row;
            attributes["org.pepsoft.minecraftVersion"]=Version.parse(attributes["org.pepsoft.minecraftVersion"]);
            Object.assign(this,fields,{
                minHeights:Int32Array.from(row.minHeights),maxHeights:Int32Array.from(row.maxHeights),
                supportedDimensions:readOnlyList(row.supportedDimensions),
                supportedGenerators:readOnlyList(row.supportedGenerators.map(name=>Generator.valueOf(name))),
                supportedGameTypes:readOnlyList(row.supportedGameTypes.map(name=>GameType.valueOf(name))),
                capabilities:fixedSet(...row.capabilities.map(name=>Capability.valueOf(name))),
                attributes:fixedMap(...Object.entries(attributes).flat())
            });
            DefaultPlugin[symbol]=this;
            Object.freeze(this);
        }
        static getById(id) { return platforms.find(p=>p.id===id) ?? null; }
        getAttribute(key) { return key.get(this.attributes); }
        supportsBiomes() {
            return [Capability.BIOMES,Capability.BIOMES_3D,Capability.NAMED_BIOMES].some(c=>this.capabilities.contains(c));
        }
        isCompatible(world) {
            for (const [label,height,min,max] of [["lower",world.getMinHeight(),this.minMinHeight,this.maxMinHeight],
                    ["upper",world.getMaxHeight(),this.minMaxHeight,this.maxMaxHeight]]) {
                const prefix="World "+label+" build limit ("+height+") is ";
                const suffix=" "+label+" build limit supported by map format (";
                if (height<min) return prefix+"lower than the minimum"+suffix+min+")";
                if (height>max) return prefix+"higher than the maximum"+suffix+max+")";
            }
            for (const d of world.getDimensions()) {
                const a=d.getAnchor();
                if (a.role===Role.DETAIL && !a.invert && !this.supportedDimensions.contains(a.dim))
                    return "Map format does not support dimension "+a.getDefaultName();
            }
            return null;
        }
        equals(other) { return this===other; }
        hashCode() { return hash(this.id); }
        toString() { return this.displayName; }
    }
    Object.assign(Platform,{
        Capability,
        ATTRIBUTE_GRASS_BLOCK_NAME:new AttributeKey("blocks.grass_block.name","minecraft:grass_block"),
        ATTRIBUTE_WATER_OPACITY:new AttributeKey("blocks.water.opacity",1),
        ATTRIBUTE_DATAPACK_DESCRIPTOR_OVERWORLD:new AttributeKey("datapack.descriptor.overworld")
    });
    const platforms=readOnlyList(catalog.platforms.map(row=>new Platform(row)));
    DefaultPlugin.DEFAULT_JAVA_PLATFORMS=platforms;
    const manager={
        getAllPlatforms:()=>platforms,
        getDefaultExportDir() {
            const path=call("platformExportDirectory");
            return path==null ? null : new File(path);
        }
    };
    function register(types) {
        types.set("org.pepsoft.util.Version",Version);
        types.set("org.pepsoft.worldpainter.Version",{
            VERSION:__version, BUILD:catalog.build, VERSION_OBJ:Version.parse(__version),
            isSnapshot:()=>__version.includes("SNAPSHOT")
        });
        for (const [name,type] of Object.entries({Constants,Platform,Generator,DefaultPlugin,
                "Platform$Capability":Capability,"plugins.PlatformManager":{getInstance:()=>manager}}))
            types.set("org.pepsoft.worldpainter."+name,type);
    }
    return {register,bundled,minecraft:catalog.minecraft,layers:catalog.layers,defaultLayers:catalog.defaultLayers,platforms,Platform,DefaultPlugin,Capability,Constants,Generator,structures:catalog.structures,reservedBiomeIds:new Set(catalog.reservedBiomeIds)};
};
