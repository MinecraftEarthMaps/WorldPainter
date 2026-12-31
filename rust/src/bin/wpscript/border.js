// SPDX-License-Identifier: GPL-3.0-or-later
// BorderChunkFactory, WallChunk and the versioned biome tables used by both.
globalThis.__borderBindings=function({types,register,platformBindings,First,Material}) {
    const root="org.pepsoft.worldpainter.", {Capability,DefaultPlugin,Constants}=platformBindings;
    const modernId=globalThis.__modernBiome,makeFloor=globalThis.__borderFloor;
    delete globalThis.__modernBiome;
    delete globalThis.__borderFloor;
    const tables={"1.1":[],"1.12":[],"1.17":[],"1.21":[]};
    for (const row of globalThis.__biomeInfo.trimEnd().split("\n")) {
        const [version,id,name,source,...mask]=row.split("\t");
        tables[version][Number(id)]={name,source,mask};
    }
    delete globalThis.__biomeInfo;

    class BiomeScheme {
        constructor(table) {this.table=table;}
        getClass() {return this.constructor;}
        getBiomeCount() {return this.table.length;}
        isBiomePresent(id) {return this.table[id]!=null;}
        getBiomeName(id) {
            if (id<0 || id>=this.table.length) throw new RangeError("Invalid biome index "+id);
            return this.table[id]?.name ?? null;
        }
        getPattern(id) {
            const entry=this.table[id];
            if (!entry?.mask.length) return null;
            return entry.pattern ??= Array.from({length:16},(_,x)=>entry.mask.map(row=>(parseInt(row,16)&(1<<x))!==0));
        }
        getColour(id,scheme) {
            const entry=this.table[id];
            if (!entry) throw new Error("Invalid biome "+id);
            if (!Number.isNaN(Number(entry.source))) return Number(entry.source);
            const colour=scheme.getColour(Material[entry.source]);
            // The pale garden mixes oak leaves with white, halving each channel before addition.
            return this.table===tables["1.21"] && id===245 ? ((colour>>1)&0x7f7f7f)+0x7f7f7f : colour;
        }
        getStringId(id) {
            const value=this.table===tables["1.21"] ? modernId(id) : this.isBiomePresent(id) ? String(id) : null;
            if (value==null) throw new Error("Invalid biome "+id);
            return value;
        }
        setSeed() {}
        getBiomes() {throw new Error("UnsupportedOperationException");}
    }
    register(root+"BiomeScheme",BiomeScheme);
    function scheme(name,names) {
        const Info=register(root+"biomeschemes."+name,class extends BiomeScheme {});
        return Info.INSTANCE=new Info(names);
    }
    const region=scheme("Minecraft1_1BiomeInfo",tables["1.1"]);
    const anvil=scheme("Minecraft1_12BiomeInfo",tables["1.12"]);
    const numeric=scheme("Minecraft1_17BiomeInfo",tables["1.17"]);
    const named=scheme("StaticBiomeInfo",tables["1.21"]);
    class BiomeUtils {
        constructor(d) {
            this.custom=arguments.length ? new Map() : null;
            if (this.custom && d.getCustomBiomes()!=null) {
                for (const b of d.getCustomBiomes()) this.custom.set(this.biomeIndex(b.getId()),b.getName());
            }
        }
        biomeIndex(id) {
            id|=0;
            if (id<0 || id>=256) throw new RangeError("ArrayIndexOutOfBoundsException: Index "+id+" out of bounds for length 256");
            return id;
        }
        static getBiomeScheme(platform) {
            const v=platform.getAttribute(DefaultPlugin.ATTRIBUTE_MC_VERSION);
            if (v.isAtLeast(Constants.V_1_18)) return named;
            if (v.isAtLeast(Constants.V_1_15)) return numeric;
            return v.equals(Constants.V_1_1) ? region : anvil;
        }
        static getAllBiomes(platform,manager) {
            const scheme=BiomeUtils.getBiomeScheme(platform),ids=new (types.get("java.util.ArrayList"))();
            for (let i=0;i<scheme.getBiomeCount();i++) if (scheme.isBiomePresent(i)) ids.add(i);
            if (platform.capabilities.contains(Capability.NAMED_BIOMES)) ids.sort((i,j)=>{
                const a=scheme.getBiomeName(i),b=scheme.getBiomeName(j);
                return a<b ? -1 : a>b ? 1 : 0;
            });
            for (const b of manager?.getCustomBiomes() ?? []) ids.add(b.getId());
            return ids;
        }
        findBiomeName(id) {
            const value=modernId(this.biomeIndex(id)) ?? this.custom.get(id|0);
            if (value==null) throw new Error("Biome "+id+" is not a valid default or custom biome");
            return value;
        }
        set2DBiome(chunk,x,z,id) {
            if (chunk.isBiomesSupported()) return chunk.setBiome(x,z,id);
            const numeric=chunk.is3DBiomesSupported();
            if (!numeric && !chunk.isNamedBiomesSupported()) throw new Error("Chunk of type "+chunk.getClass().getSimpleName()+" does not support any type of biomes");
            const value=numeric ? id : this.findBiomeName(id);
            const max=chunk.getMaxHeight()>>2;
            for (let y=chunk.getMinHeight()>>2;y<max;y++) {
                if (numeric) chunk.set3DBiome(x>>2,y,z>>2,value);
                else chunk.setNamedBiome(x>>2,y,z>>2,value);
            }
        }
        set3DBiome(chunk,x,y,z,id) {
            if (chunk.is3DBiomesSupported()) chunk.set3DBiome(x,y,z,id);
            else if (chunk.isNamedBiomesSupported()) chunk.setNamedBiome(x,y,z,this.findBiomeName(id));
            else throw new Error("Chunk of type "+chunk.getClass().getSimpleName()+" does not support any type of 3D biomes");
        }
    }
    register(root+"util.BiomeUtils",BiomeUtils);

    function create(cx,cy,d,platform,exporters,wall) {
        const {Stage,ChunkCreationResult}=types.get("org.pepsoft.minecraft.ChunkFactory");
        const AtomicLong=types.get("java.util.concurrent.atomic.AtomicLong"),clock=types.get("java.lang.System").nanoTime;
        const min=d.getMinHeight(),max=d.getMaxHeight(),top=max-1,biomes=new BiomeUtils();
        const kind=wall ? null : d.getBorder().name(),level=wall ? 0 : d.getBorderLevel();
        const roof=wall ? null : d.getRoofType()?.name();
        const solid=wall || kind==="BARRIER",empty=kind==="VOID";
        const wet=kind==="WATER" || kind==="LAVA";
        const seed=d.getSeed(),terrain=types.get(root+"Terrain");
        const [height,render]=solid || empty ? [] : makeFloor(seed,level,min,max,d.isBottomless());
        const result=new ChunkCreationResult(),start=clock();
        const manager=types.get(root+"plugins.PlatformManager").getInstance();
        const chunk=result.chunk=manager.createChunk(platform,cx,cy,min,max);
        let biome=1;
        if (!wall) {
            const dim=d.getAnchor().dim;
            if (dim===1) biome=8;
            else if (dim===2) biome=9;
            else if (kind==="WATER") biome=0;
            else if ((empty || solid) && BiomeUtils.getBiomeScheme(platform).isBiomePresent(127)) biome=127;
        }
        const copy=platform.supportsBiomes();
        if (copy && !wall) for (let i=0;i<16;i++) for (let j=0;j<16;j++) biomes.set2DBiome(chunk,i,j,biome);
        const fill=wall && d.getWallType()?.name()==="BEDROCK" ? Material.BEDROCK : Material.BARRIER;
        const fluid=kind==="WATER" ? Material.STATIONARY_WATER : kind==="LAVA" ? Material.STATIONARY_LAVA : null;
        const sub=render ? d.getSubsurfaceMaterial() : null;
        for (let i=0;i<16;i++) for (let j=0;j<16;j++) {
            if (copy && wall) biomes.set2DBiome(chunk,i,j,biome);
            if (solid) {
                for (let z=min;z<max;z++) chunk.setMaterial(i,z,j,fill);
            } else if (!empty) {
                const x=(cx<<4)|i,y=(cy<<4)|j;
                render(x,y,(a,b,h)=>d.getTopLayerDepth(a,b,h),(z,block,h)=>{
                    if (block==="fluid" && !fluid) return;
                    const material=block==="fluid" ? fluid : block==="bedrock" ? Material.BEDROCK
                        : (block==="subsurface" ? sub : terrain.BEACHES).getMaterial(platform,seed,x,y,z,h);
                    chunk.setMaterial(i,z,j,material);
                });
            }
            if (roof==="BEDROCK") chunk.setMaterial(i,top,j,Material.BEDROCK);
            else if (roof && !solid) chunk.setMaterial(i,top,j,Material.BARRIER);
            chunk.setHeight(i,j,solid || roof ? top : empty ? min : Math.min(top,level+1));
        }
        if (render) {
            const minimum=d.getMinimumLayers();
            if (!minimum.isEmpty()) {
                const tile=new (types.get(root+"Tile"))(cx>>3,cy>>3,min,max);
                tile.getHeight=(u,v)=>height(((cx>>3)<<7)|u,((cy>>3)<<7)|v);
                tile.getIntHeight=(u,v)=>Math.round(tile.getHeight(u,v));
                tile.getWaterLevel=()=>level;
                for (const layer of minimum) {
                    const e=exporters.get(layer);
                    if (e instanceof First) e.render(tile,chunk);
                }
            }
        }
        chunk.setTerrainPopulated(wall || !(platform.capabilities.contains(Capability.POPULATE) && d.isPopulate()));
        result.stats.surfaceArea=256;
        result.stats.waterArea=wet ? 256 : 0;
        result.stats.timings.set(Stage.BORDER_CHUNKS,new AtomicLong(clock()-start));
        return result;
    }
    register(root+"exporting.BorderChunkFactory",class {
        static create(x,z,d,p,exporters) {return create(x,z,d,p,exporters,false);}
    });
    register(root+"exporting.WallChunk",class {
        static create(x,z,d,p) {return create(x,z,d,p,null,true);}
    });
    return BiomeUtils;
};
