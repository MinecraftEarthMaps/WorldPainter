// SPDX-License-Identifier: GPL-3.0-or-later
// WorldPainter MapGenerator and its mutable SuperflatPreset and JNBT objects.
globalThis.__generatorBindings = function(call,enumType,ArrayList,HashMap,{Generator,Platform,structures}) {
    const Warning=enumType(["AUTO_BIOMES_ENABLED","AUTO_BIOMES_DISABLED","MISSING_CUSTOM_TERRAINS","SUPERFLAT_SETTINGS_RESET","GAME_TYPE_RESET"]);
    const Structure=enumType(structures);
    const long=v=>BigInt.asIntN(64,BigInt(v));
    class Tag {
        constructor(name,value) { this.name=name ?? ""; this.value=value; }
        getName() { return this.name; }
        getValue() { return this.value; }
        clone() { return restoreTag(this.toJSON()); }
        toJSON() { return {name:this.name,kind:this.constructor.kind,value:this.value}; }
    }
    class NumberTag extends Tag {
        intValue() { return typeof this.value==="bigint" ? Number(BigInt.asIntN(32,this.value)) :
            Math.trunc(Math.min(2147483647,Math.max(-2147483648,this.value)))|0; }
        longValue() { return typeof this.value==="bigint" ? this.value : BigInt(this.intValue()); }
        toJSON() {
            const tag=super.toJSON();
            if (typeof tag.value==="bigint") tag.value=String(tag.value);
            return tag;
        }
    }
    class CompoundTag extends Tag {
        containsTag(key) { return this.value.has(key); }
        getTag(key) { return this.value.get(key) ?? null; }
        setTag(key,value) { this.value.set(key,value); }
        toJSON() { return {name:this.name,kind:"Compound",value:Array.from(this.value,([k,v])=>[k,v.toJSON()])}; }
    }
    class ListTag extends Tag {
        constructor(name,type,values) { super(name,values); this.type=type; }
        getType() { return this.type; }
        toJSON() {
            return {name:this.name,kind:"List",value:{element:this.type.kind,items:Array.from(this.value,t=>t.toJSON())}};
        }
    }
    class StringTag extends Tag { constructor(name,v) { super(name,String(v)); } }
    const tags={Compound:CompoundTag,List:ListTag,String:StringTag};
    for (const [kind,convert] of Object.entries({Byte:v=>(v<<24)>>24,Short:v=>(v<<16)>>16,Int:v=>v|0,
            Long:long,Float:Math.fround,Double:Number})) {
        tags[kind]=class extends NumberTag { constructor(name,value) { super(name,convert(value)); } };
    }
    for (const [kind,type] of [["ByteArray",Int8Array],["IntArray",Int32Array],["LongArray",BigInt64Array]]) {
        tags[kind]=class extends Tag {
            constructor(name,values) {
                super(name,values instanceof type ? values : type.from(values,kind==="LongArray" ? long : Number));
            }
            toJSON() { return {name:this.name,kind,value:Array.from(this.value,kind==="LongArray" ? String : Number)}; }
        };
    }
    for (const [kind,type] of Object.entries(tags)) type.kind=kind;
    function restoreTag({name,kind,value}) {
        if (kind==="Compound") return new CompoundTag(name,new HashMap(value.map(([k,v])=>[k,restoreTag(v)])));
        if (kind==="List") return new ListTag(name,tags[value.element],new ArrayList(value.items.map(restoreTag)));
        return new tags[kind](name,value);
    }

    class Layer {
        constructor(materialName,thickness) { this.setMaterialName(materialName); this.setThickness(thickness); }
        getMaterialName() { return this.materialName; }
        setMaterialName(name) { this.materialName=String(name); }
        getThickness() { return this.thickness; }
        setThickness(n) { this.thickness=n|0; }
        equals(other) { return other instanceof Layer && other.materialName===this.materialName && other.thickness===this.thickness; }
        toString() { return "Layer{materialName='"+this.materialName+"', thickness="+this.thickness+"}"; }
    }
    class Builder {
        constructor(biome,...types) {
            this.biome=biome;
            this.layers=new ArrayList();
            this.structures=new HashMap();
            for (const type of types.flat()) {
                if (this.structures.has(type)) throw new Error("Duplicate structure "+type);
                this.structures.set(type,new HashMap());
            }
        }
        addLayer(name,n) { this.layers.add(new Layer(name,n)); return this; }
        getLayerDepth() { return this.layers.reduce((total,l)=>(total+l.getThickness())|0,0); }
        build() { return new SuperflatPreset(this.biome,this.layers,this.structures); }
    }
    class SuperflatPreset {
        constructor(biome,layers,structures,features,lakes) {
            this.layers=layers;
            this.setStructures(structures);
            this.biome=-1;
            this.name=null;
            if (arguments.length===5) {
                this.name=biome;
                this.features=!!features;
                this.lakes=!!lakes;
            } else this.biome=biome|0;
        }
        static builder(...args) { return new Builder(...args); }
        static defaultPreset(platform) {
            return this.builder(1).addLayer("minecraft:bedrock",1).addLayer("minecraft:dirt",2)
                .addLayer(platform.getAttribute(Platform.ATTRIBUTE_GRASS_BLOCK_NAME),1).build();
        }
        getBiome() { return this.biome; }
        setBiome(b) { this.biome=b|0; }
        getBiomeName() { return this.name; }
        setBiomeName(name) { this.name=name; }
        getLayers() { return this.layers; }
        setLayers(layers) { this.layers=layers; }
        getStructures() { return this.structures; }
        setStructures(map) {
            this.structures=new HashMap(Array.from(map,([k,v])=>[k,new HashMap(v)]));
            this.features=this.structures.has(Structure.DECORATION);
            this.lakes=this.structures.has(Structure.LAKE) || this.structures.has(Structure.LAVA_LAKE);
        }
        isFeatures() { return this.features; }
        setFeatures(v) { this.features=!!v; }
        isLakes() { return this.lakes; }
        setLakes(v) { this.lakes=!!v; }
        equals(other) {
            if (!(other instanceof SuperflatPreset) || this.biome!==other.biome ||
                this.layers.length!==other.layers.length || this.structures.size()!==other.structures.size()) return false;
            for (const [key,params] of this.structures) {
                const right=other.structures.get(key);
                if (!right || params.size()!==right.size()) return false;
                for (const [k,v] of params) if (right.get(k)!==v) return false;
            }
            return this.layers.every((layer,i)=>layer.equals(other.layers[i]));
        }
        toString() {
            const format=(map,value)=>"{"+Array.from(map,([k,v])=>k+"="+value(v)).join(", ")+"}";
            return "SuperflatPreset{biome="+this.biome+", layers=["+this.layers.join(", ")+
                "], structures="+format(this.structures,p=>format(p,String))+"}";
        }
        toJSON() {
            return {biome:this.biome,name:this.name,features:this.features,lakes:this.lakes,
                layers:Array.from(this.layers,l=>[l.materialName,l.thickness]),
                structures:Object.fromEntries(Array.from(this.structures,([k,v])=>[k.name().toLowerCase(),Object.fromEntries(v)]))};
        }
        static restore(data) {
            const layers=new ArrayList(data.layers.map(([key,n])=>new Layer(key,n)));
            const structures=new HashMap(Object.entries(data.structures).map(([key,v])=>
                [Structure.valueOf(key.toUpperCase()),new HashMap(Object.entries(v))]));
            const result=new SuperflatPreset(data.name,layers,structures,data.features,data.lakes);
            result.setBiome(data.biome);
            return result;
        }
        toMinecraft1_12_2() { return call("flatConversion","legacy",this); }
        toMinecraft1_15_2() { return restoreTag(call("flatConversion","1.15",this)); }
        toMinecraft1_18_0() { return restoreTag(call("flatConversion","1.18",this)); }
        static fromMinecraft1_12_2(text) { return this.restore(call("flatConversion","parse",text)); }
        static fromMinecraft1_15_2(tag) { return this.fromTag(tag,false); }
        static fromMinecraft1_18_0(tag) { return this.fromTag(tag,true); }
        static fromTag(tag,modern) {
            const name=tag.getTag("biome").getValue();
            const layers=new ArrayList(Array.from(tag.getTag("layers").getValue(),l=>
                new Layer(l.getTag("block").getValue(),l.getTag("height").intValue())));
            const structures=new HashMap();
            if (!modern) for (const t of tag.getTag("structures").getValue().values()) {
                const params=new HashMap(Array.from(t.getValue(),([k,v])=>[k,v.getValue()]));
                structures.put(Structure.valueOf(t.getName().toUpperCase()),params);
            }
            const result=new SuperflatPreset(name,layers,structures,modern && tag.getTag("features").intValue()!==0,
                modern && tag.getTag("lakes").intValue()!==0);
            result.setBiome(call("flatBiome",name,modern));
            return result;
        }
    }
    Object.assign(SuperflatPreset,{Layer,Structure,Builder});
    class MapGenerator {
        constructor(type) { this.type=Generator.valueOf(type); }
        getType() { return this.type; }
        toString() { return this.type.name(); }
        toJSON() { return {kind:this.type.name()}; }
        static fromLegacySettings(type,seed,name,options,platform,warning) {
            switch (type) {
                case Generator.DEFAULT: case Generator.LARGE_BIOMES: case Generator.BUFFET: case Generator.CUSTOMIZED:
                    return new SeededGenerator(type,seed);
                case Generator.CUSTOM: return new CustomGenerator(name,options instanceof Tag ? options : null);
                case Generator.UNKNOWN: return MapGenerator.UNKNOWN;
                case Generator.FLAT:
                    try {
                        if (options instanceof StringTag) options=options.getValue();
                        if (typeof options==="string" && options.trim()) return new SuperflatGenerator(SuperflatPreset.fromMinecraft1_12_2(options));
                        if (options instanceof CompoundTag) return new SuperflatGenerator(SuperflatPreset.fromMinecraft1_15_2(options));
                    } catch (_) { /* Java falls back to the platform preset on a malformed legacy option. */ }
                    if (warning) (typeof warning==="function" ? warning : warning.accept.bind(warning))(Warning.SUPERFLAT_SETTINGS_RESET);
                    return new SuperflatGenerator(SuperflatPreset.defaultPreset(platform));
                default: throw new Error("Unknown generator type "+type);
            }
        }
    }
    MapGenerator.UNKNOWN=new MapGenerator(Generator.UNKNOWN);
    class SeededGenerator extends MapGenerator {
        constructor(type,seed) { super(type); this.setSeed(seed); }
        setSeed(seed) { this.seed=long(seed); }
        getSeed() { return this.seed; }
        toString() { return super.toString()+"(seed="+this.seed+")"; }
        toJSON() { return {...super.toJSON(),seed:String(this.seed)}; }
    }
    class SuperflatGenerator extends MapGenerator {
        constructor(settings) { super(Generator.FLAT); this.settings=settings; }
        getSettings() { return this.settings; }
        toString() { return "FLAT(settings="+this.settings+")"; }
        toJSON() { return {...super.toJSON(),settings:this.settings}; }
    }
    class CustomGenerator extends MapGenerator {
        constructor(name,settings) { super(Generator.CUSTOM); this.name=name; this.settings=settings; }
        getName() { return this.name; }
        getSettings() { return this.settings; }
        toString() { return "CUSTOM(name="+this.name+(this.settings ? ", "+this.settings : "")+")"; }
        toJSON() { return {...super.toJSON(),name:this.name,settings:this.settings}; }
    }
    function restore(data) {
        if (data==null) return null;
        if (data.seed!=null) return new SeededGenerator(data.kind,data.seed);
        if (data.kind==="FLAT") return new SuperflatGenerator(data.settings==null ? null : SuperflatPreset.restore(data.settings));
        if (data.kind==="CUSTOM") return new CustomGenerator(data.name,data.settings && restoreTag(data.settings));
        return MapGenerator.UNKNOWN;
    }
    const sync=new WeakMap();
    function bind(api,invoke) {
        let current,previous;
        api.getGenerator=()=>{
            if (current===undefined) {
                current=restore(invoke("getGenerator"));
                previous=JSON.stringify(current);
            }
            return current;
        };
        function flush() {
            if (current===undefined) return;
            const next=JSON.stringify(current);
            if (previous!==next) {
                invoke("setGenerator",current);
                previous=next;
            }
        }
        api.setGenerator=value=>{
            if (value!=null && !(value instanceof MapGenerator)) throw new TypeError("Expected a MapGenerator");
            current=value ?? null;
            flush();
        };
        sync.set(api,flush);
    }
    function register(types) {
        for (const [name,type] of Object.entries({MapGenerator,SeededGenerator,SuperflatGenerator,CustomGenerator,
                SuperflatPreset,SuperflatPreset$Layer:Layer,SuperflatPreset$Structure:Structure,SuperflatPreset$Builder:Builder}))
            types.set("org.pepsoft.minecraft."+name,type);
        types.set("org.pepsoft.worldpainter.World2$Warning",Warning);
        types.set("org.jnbt.Tag",Tag);
        types.set("org.jnbt.NumberTag",NumberTag);
        for (const [kind,type] of Object.entries(tags)) types.set("org.jnbt."+kind+"Tag",type);
    }
    return {Warning,restore,bind,register,flush:api=>sync.get(api)?.()};
};
