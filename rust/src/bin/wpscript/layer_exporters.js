// SPDX-License-Identifier: GPL-3.0-or-later
// Layer.getExporterType and the interfaces inspected by scripts when choosing
// layers for a particular export pass. World export itself runs in Rust.
globalThis.__layerExporterBindings=function({types,enumType,fixedSet,EnumSet,Material,platformBindings,builtins,stateMaterial,JavaExportSettings}) {
    const root="org.pepsoft.worldpainter.", layers=root+"layers.", exporting=root+"exporting.";
    const Layer=types.get(layers+"Layer"), Combined=types.get(layers+"CombinedLayer");
    const Tunnel=types.get(layers+"tunnel.TunnelLayer"), Geometry=types.get(root+"util.GeometryUtil");
    const {DefaultPlugin,Constants,Capability}=platformBindings;
    const coverProfile=globalThis.__coverProfile;
    delete globalThis.__coverProfile;
    function register(name,type) {
        const simple=name.slice(Math.max(name.lastIndexOf("."),name.lastIndexOf("$"))+1);
        Object.defineProperties(type,{
            name:{value:simple}, getName:{value:()=>name},getSimpleName:{value:()=>simple},
            isInstance:{value:v=>v instanceof type},
            isAssignableFrom:{value:t=>t===type || t?.prototype instanceof type}
        });
        types.set(name,type);
        return type;
    }
    function contract(name,accepts) {
        class Interface {
            static [Symbol.hasInstance](value) { return accepts(value?.constructor); }
        }
        return register(name,Interface);
    }
    const passes=new Map();
    const implementsPass=(type,pass)=>passes.get(type)?.includes(pass) ?? false;
    contract(exporting+"LayerExporter",t=>passes.has(t));
    const First=contract(exporting+"FirstPassLayerExporter",t=>implementsPass(t,"first"));
    const Second=contract(exporting+"SecondPassLayerExporter",t=>implementsPass(t,"second"));
    const Incidental=contract(exporting+"IncidentalLayerExporter",t=>implementsPass(t,"incidental"));
    for (const type of [First,Second,Incidental]) passes.set(type,[]);
    const Stage=enumType(["CARVE","ADD_FEATURES"]);
    Second.Stage=Stage;
    types.set(exporting+"SecondPassLayerExporter$Stage",Stage);
    const {CARVE,ADD_FEATURES}=Stage;
    contract(layers+"LayerContainer",t=>t===Combined || t?.prototype instanceof Combined);
    contract(root+"plugins.LayerProvider",t=>t===DefaultPlugin);
    class AbstractLayerExporter {
        constructor(dimension,platform,settings,layer) {
            Object.assign(this,{dimension,platform,settings,layer});
        }
        getClass() { return this.constructor; }
        getLayer() { return this.layer; }
        getDimension() { return this.dimension; }
    }
    register(exporting+"AbstractLayerExporter",AbstractLayerExporter);
    passes.set(AbstractLayerExporter,[]);
    const exporter=(path,type,flags=[])=>{
        const name=layers+path;
        const settings=types.get(name);
        if (settings && settings!==type) Object.assign(type,settings);
        passes.set(type,flags);
        return register(name,type);
    };
    const base=exporter("exporters.AbstractCavesExporter",class extends AbstractLayerExporter {});
    const tunnelBase=exporter("tunnel.AbstractTunnelLayerExporter",class extends base {});
    const objects=types.get(layers+"exporters.WPObjectExporter");
    Object.setPrototypeOf(objects.prototype,AbstractLayerExporter.prototype);
    Object.setPrototypeOf(objects,AbstractLayerExporter);
    exporter("exporters.WPObjectExporter",objects);
    Layer.prototype.getExporterType=()=>null;
    Layer.prototype.getExporter=function(d,p,settings) {
        const type=this.getExporterType();
        return type==null ? null : new type(d,p,settings,this);
    };
    const singleton=layer=>builtins.get(layer).constructor;
    function bind(layer,path,parent,flags,stages,custom=false,init=null) {
        const type=exporter(path,class extends parent {
            constructor(d,p,settings,owner) {
                const helper=parent===tunnelBase ? owner : null;
                if (custom) {owner=settings; settings=null;}
                super(d,p,settings,owner ?? builtins.get(layer));
                // WPObjectExporter also supplies static helpers and has no
                // constructor of its own in the scripting bindings.
                if (parent===objects) Object.assign(this,{dimension:d,platform:p,settings,layer:owner});
                if (parent===tunnelBase) {
                    this.helper=helper ?? owner.getHelper(d);
                    if (owner.getLayerMode()===Tunnel.LayerMode.FLOATING) {
                        this.outer=d;
                        this.dimension=owner.floorDimension(d);
                    }
                }
                if (init) init(this);
            }
        },flags);
        if (stages) type.prototype.getStages=stages;
        if (layer!=null) {
            const target=typeof layer==="string" ? singleton(layer) : layer;
            target.prototype.getExporterType=()=>type;
            if (custom) target.prototype.getExporter=function(d,p) {return new type(d,p,this);};
        }
        return type;
    }
    const first=["first"], second=["second"], incidental=["second","incidental"];
    const carve=()=>fixedSet(CARVE), features=()=>fixedSet(ADD_FEATURES), both=()=>EnumSet.of(CARVE,ADD_FEATURES);
    const Resources=bind("Resources","exporters.ResourcesExporter",AbstractLayerExporter,first,null,false,initResources);
    const Void=bind("Void","exporters.VoidExporter",AbstractLayerExporter,second,carve);
    const Frost=bind("Frost","exporters.FrostExporter",AbstractLayerExporter,second,features,false,
        exporter=>{exporter.settings ??= new Frost.FrostSettings();});
    const River=bind("River","exporters.RiverExporter",AbstractLayerExporter,second,features,false,
        exporter=>{exporter.settings ??= new River.RiverSettings();});
    bind("Annotations","exporters.AnnotationsExporter",AbstractLayerExporter,second,features);
    const newCaveExporter=__newCaveExporter, cavePasses=new WeakMap();
    delete globalThis.__newCaveExporter;
    function cavePass(exporter,area,exported,world,carving,key) {
        const {layer,dimension:d,settings:s,platform}=exporter;
        const tunnels=key==="Caves", chasms=key==="Chasms", useChunk=carving && !tunnels;
        const {min,max}=coverLimits(exporter);
        const everywhere=s["get"+key+"EverywhereLevel"]();
        const all=tunnels ? everywhere!==0 : d.getLayerSettings(layer)?.isApplyEverywhere(), empty=builtins.get("Void");
        const biomes=platform.capabilities.contains(Capability.BIOMES_3D) || platform.capabilities.contains(Capability.NAMED_BIOMES);
        const plants=types.get(layers+"plants.Plants").ALL_PLANTS;
        const ids=new Map(), states=[];
        const materials=new Map([["air",Material.AIR],["glass",Material.GLASS],
            ["water[level=0]",tunnels ? Material.STATIONARY_WATER : Material.WATER],
            ["lava[level=0]",tunnels ? Material.STATIONARY_LAVA : Material.LAVA]]);
        let tile,chunk;
        cavePasses.get(exporter)({
            area,exported,carving,chasms,tunnels,everywhere,min,max,bottomless:d.isBottomless(),seed:BigInt(d.getSeed()),
            dimensionMin:d.getMinHeight(),worldMax:world.getMaxHeight(),
            present:(cx,cy)=>world.isChunkPresent(cx,cy),
            painted:(x,y)=>d.getLayerValueAt(layer,x,y)>0,
            minimum:s.getMinimumLevel(),maximum:s.getMaximumLevel(),water:s.getWaterLevel(),
            lava:s.isFloodWithLava(),glass:!tunnels && s.isGlassCeiling(),breaking:s.isSurfaceBreaking(),
            leaveWater:s.isLeaveWater(),
            tile(tx,ty) {
                tile=d.getTile(tx,ty);
                return tile!=null && (all || (tunnels ? tile.hasLayer(layer) : tile.containsOneOf(layer)));
            },
            chunk(cx,cy) {
                if (!world.isChunkPresent(cx,cy)) return false;
                if (carving) chunk=world.getChunkForEditing(cx,cy);
                return true;
            },
            strength:(x,y)=>!tunnels && tile.getBitLayerValue(empty,x,y) ? null : Math.max(everywhere,tile.getLayerValue(layer,x,y)),
            height:(x,y)=>tile.getIntHeight(x,y),
            ceiling:(x,y)=>tile.getIntHeight(x,y),
            setHeight:(x,y)=>chunk.setHeight(x,y,1),
            terrain:(x,y)=>d.getIntHeightAt(x,y),
            depth:(x,y,h)=>d.getTopLayerDepth(x,y,h),
            read(x,y,z) {
                const m=useChunk ? chunk.getMaterial(x&15,z,y&15) : world.getMaterialAt(x,y,z);
                if (!ids.has(m)) {
                    ids.set(m,states.length);
                    states.push(blockState(m));
                }
                return ids.get(m);
            },
            lookup:i=>states[i],
            write(x,y,z,state) {
                if (!materials.has(state)) materials.set(state,stateMaterial(state));
                const m=materials.get(state);
                if (useChunk) chunk.setMaterial(x&15,z,y&15,m);
                else world.setMaterialAt(x,y,z,m);
            },
            biome(x,y,z,id) {
                if (!biomes) return;
                const c=world.getChunkForEditing(x>>4,y>>4), a=(x&15)>>2, b=(y&15)>>2;
                if (c.is3DBiomesSupported()) c.set3DBiome(a,z>>2,b,id);
                else if (c.isNamedBiomesSupported())
                    c.setNamedBiome(a,z>>2,b,id===175 ? "minecraft:lush_caves" : "minecraft:dripstone_caves");
                else throw new Error("Chunk does not support 3D biomes");
            },
            plant(x,y,z,index,growth,inverted) {
                const plant=plants[index].realise(growth,platform);
                if (inverted) objects.renderObjectInverted(world,platform,plant,x,y,z);
                else objects.renderObject(world,d,platform,plant,x,y,z);
            }
        });
        return null;
    }
    for (const key of ["Caves","Caverns","Chasms"]) {
        const path="exporters."+key+"Exporter";
        const Settings=types.get(layers+path+"$"+key+"Settings");
        const type=bind(key,path,base,second,function() {
            return this.decorationEnabled ? fixedSet(CARVE,ADD_FEATURES) : carve();
        },false,exporter=>{
            if (!(exporter.settings instanceof Settings)) exporter.settings=new Settings();
            const decoration=exporter.settings.getCaveDecorationSettings();
            const modern=exporter.platform.getAttribute(DefaultPlugin.ATTRIBUTE_MC_VERSION).isAtLeast(Constants.V_1_17);
            cavePasses.set(exporter,newCaveExporter({seed:BigInt(exporter.dimension.getSeed()),modern,decorations:decoration?.data ?? null}));
            exporter.decorationEnabled=!!decoration && decoration.constructor.Decoration.values().some(v=>
                (modern || v.name()==="BROWN_MUSHROOM") && decoration.isEnabled(v));
        });
        type.prototype.render=()=>null;
        type.prototype.carve=function(area,exportedArea,world) {
            return cavePass(this,area,exportedArea,world,true,key);
        };
        type.prototype.addFeatures=function(area,exportedArea,world) {
            return cavePass(this,area,exportedArea,world,false,key);
        };
    }
    const trees=bind(types.get(layers+"TreeLayer"),"exporters.TreesExporter",AbstractLayerExporter,incidental,features,false,
        exporter=>{exporter.settings ??= new trees.TreeLayerSettings(exporter.layer);});
    const SwampExporter=bind("SwampLand","trees.SwampLandExporter",trees,incidental,features);
    const Bo2=bind(types.get(layers+"Bo2Layer"),"bo2.Bo2LayerExporter",objects,incidental,features,true);
    const PlantExporter=bind(types.get(layers+"plants.PlantLayer"),"plants.PlantLayerExporter",objects,incidental,features,true,
        exporter=>{
            let total=0;
            for (const settings of exporter.layer.getConfiguredPlants().values()) total+=settings.occurrence;
            if (total>2147483647) throw new Error("Total occurrence of plants configured on PlantLayer "+exporter.layer+" higher than 2147483647");
            exporter.empty=total<=0;
        });
    const Cover=bind(types.get(layers+"groundcover.GroundCoverLayer"),"groundcover.GroundCoverLayerExporter",
        AbstractLayerExporter,["first","incidental"],null,true,exporter=>{
            const settings=exporter.layer.getNoiseSettings();
            if (settings) {
                const Noise=types.get(root+"heightMaps.NoiseHeightMap");
                exporter.noise=new Noise(settings,135101785n);
                exporter.noiseOffset=settings.getRange();
            }
        });
    const Pockets=bind(types.get(layers+"pockets.UndergroundPocketsLayer"),"pockets.UndergroundPocketsLayerExporter",
        AbstractLayerExporter,first,null,true,initPockets);
    const cave=bind(null,"tunnel.TunnelLayerExporter",tunnelBase,second,both,true);
    const tunnelColumn=globalThis.__tunnelColumn,modernBiome=globalThis.__modernBiome;
    delete globalThis.__tunnelColumn;
    delete globalThis.__modernBiome;
    const createTerrain=globalThis.__createTerrain;
    delete globalThis.__createTerrain;
    const terrainColumn=globalThis.__terrainColumn;
    delete globalThis.__terrainColumn;
    function subsurfaceBoundary(d,x,y,h,steep) {
        let top=(h-d.getTopLayerDepth(x,y,h))|0;
        if (steep) top=Math.min(top,d.getIntHeightAt(x-1,y,2147483647),d.getIntHeightAt(x+1,y,2147483647),
            d.getIntHeightAt(x,y-1,2147483647),d.getIntHeightAt(x,y+1,2147483647));
        return top;
    }
    function patternHeight(terrain) {
        if (!terrain.isCustom()) return null;
        const m=types.get(root+"Terrain").getCustomMaterial(terrain.getCustomTerrainIndex());
        return m.getMode()===types.get(root+"MixedMaterial").Mode.LAYERED ? m.getPatternHeight() : null;
    }
    class WorldPainterChunkFactory {
        constructor(d,exporters,platform,max) {
            const anchor=types.get(root+"Dimension$LayerAnchor").TERRAIN;
            this.dimension=d;
            this.exporters=exporters;
            this.platform=platform;
            this.min=d.getMinHeight();
            this.max=Math.min(max,d.getMaxHeight());
            this.base=this.min+(d.isBottomless()?0:1);
            this.steep=d.isCoverSteepTerrain();
            this.seed=d.getSeed();
            this.sub=d.getSubsurfaceMaterial();
            this.subPattern=d.getSubsurfaceLayerAnchor()===anchor ? patternHeight(this.sub) : null;
            this.relative=d.getTopLayerAnchor()===anchor;
            this.minimumLayers=d.getMinimumLayers();
            this.underground=d.getUndergroundBiome();
            const roof=d.getRoofType(),T=types.get(root+"Terrain");
            this.roof=roof==null ? null : roof.name()==="BEDROCK" ? Material.BEDROCK : Material.BARRIER;
            this.caneTerrains=[T.GRASS,T.DESERT,T.RED_DESERT,T.BEACHES];
            this.cane=caneField(this.seed);
        }
        getMinHeight() {return this.min;}
        getMaxHeight() {return this.max;}
        getClass() {return WorldPainterChunkFactory;}
        createChunk(tile,cx,cy) {
            const {dimension:d,platform,seed,min,max,roof}=this;
            if (arguments.length===2) {
                cy=cx;
                cx=tile;
                tile=d.getTile(cx>>3,cy>>3);
                if (!tile) return null;
            }
            const ox=(cx&7)<<4,oy=(cy&7)<<4;
            if (tile.getBitLayerValue(builtins.get("ReadOnly"),ox,oy)
                || tile.getBitLayerValue(builtins.get("NotPresent"),ox,oy)) return null;
            const {Stage,ChunkCreationResult}=types.get("org.pepsoft.minecraft.ChunkFactory");
            const AtomicLong=types.get("java.util.concurrent.atomic.AtomicLong"),clock=types.get("java.lang.System").nanoTime;
            const result=new ChunkCreationResult(),stats=result.stats;
            const random=new Random(seed+BigInt(ox*3+oy*5)),caps=platform.capabilities;
            const populate=caps.contains(Capability.POPULATE) && (d.isPopulate() || tile.getBitLayerValue(builtins.get("Populate"),ox,oy));
            const copy=!d.getAnchor().invert,columns=copy && caps.contains(Capability.BIOMES);
            const volume=copy && (caps.contains(Capability.BIOMES_3D) || caps.contains(Capability.NAMED_BIOMES));
            const fallback=[1,8,9][d.getAnchor().dim],writeBiome=volumeWriter(d);
            const provider=types.get(root+"plugins.PlatformManager").getInstance().getPlatformProvider(platform);
            const start=clock(),chunk=provider.createChunk(platform,cx,cy,min,max);
            result.chunk=chunk;
            const [land,water]=createTerrain({
                min,max,ox,oy,x0:(tile.getX()<<7)|ox,y0:(tile.getY()<<7)|oy,volume,roof:roof!=null,
                underground:this.underground,
                boundary(x,y) {
                    const h=d.getIntHeightAt(x,y);
                    return (h-d.getTopLayerDepth(x,y,h))|0;
                },
                prevalent:(x,y)=>d.getMostPrevalentBiome(x,y,fallback),
                biome:(i,j,z,id)=>writeBiome(chunk,i,j,z,id),
                sample:(i,j,u,v,x,y)=>{
                    if (columns) {
                        let id=d.getLayerValueAt(builtins.get("Biome"),x,y);
                        if (id===255) {
                            id=d.getAutoBiome(tile,u,v);
                            if (id<0 || id>255) id=fallback;
                        }
                        if (chunk.isBiomesSupported()) chunk.setBiome(i,j,id);
                        else for (let z=min;z<max;z+=4) writeBiome(chunk,i,j,z,id);
                    }
                    const h=tile.getIntHeight(u,v),water=tile.getWaterLevel(u,v);
                    if (tile.getBitLayerValue(builtins.get("Void"),u,v)) return null;
                    if (this.base>min) chunk.setMaterial(i,min,j,Material.BEDROCK);
                    this.renderColumn(tile,chunk,u,v,x,y,h,water,min,random);
                    return [h,water];
                },
                finish(i,j,h) {
                    if (roof!=null) chunk.setMaterial(i,max-1,j,roof);
                    chunk.setHeight(i,j,h);
                }
            });
            chunk.setTerrainPopulated(!populate);
            stats.timings.set(Stage.TERRAIN_GENERATION,new AtomicLong(clock()-start));
            stats.landArea=land;
            stats.waterArea=water;
            for (const layer of tile.getLayers(this.minimumLayers)) {
                const e=this.exporters.get(layer);
                if (!(e instanceof First)) continue;
                const before=clock();
                e.render(tile,chunk);
                stats.timings.set(layer,new AtomicLong(clock()-before));
            }
            stats.surfaceArea=256;
            return result;
        }
        renderColumn(tile,chunk,u,v,x,y,h,water,bottom,random) {
            const {platform,seed}=this,i=u&15,j=v&15,terrain=tile.getTerrain(u,v);
            this.applySubSurface(tile,chunk,u,v,bottom);
            this.applyTopLayer(tile,chunk,u,v,bottom,false);
            if (water>h && tile.getBitLayerValue(builtins.get("FloodWithLava"),u,v)) return;
            let object=null;
            if (water<=h && this.caneTerrains.includes(terrain) && this.cane(x,y)
                && (this.isAdjacentWater(tile,h,u-1,v) || this.isAdjacentWater(tile,h,u+1,v)
                    || this.isAdjacentWater(tile,h,u,v-1) || this.isAdjacentWater(tile,h,u,v+1))) {
                const block=chunk.getBlockType(i,h,j);
                if (random.nextInt(5)>0 && [2,3,12,83].includes(block))
                    object=types.get(layers+"plants.Plants").SUGAR_CANE.realise(random.nextInt(3)+1,platform);
            }
            object ??= terrain.getSurfaceObject(platform,seed,x,y,Math.max(0,water-h));
            if (object) this.renderObject(chunk,object,i,h+1,j);
        }
        isAdjacentWater(tile,height,x,y) {
            return x>=0 && x<128 && y>=0 && y<128 && tile.getWaterLevel(x,y)===height
                && !tile.getBitLayerValue(builtins.get("FloodWithLava"),x,y)
                && !tile.getBitLayerValue(builtins.get("Frost"),x,y) && tile.getIntHeight(x,y)<height;
        }
        renderObject(chunk,object,x,y,z) {
            const height=object.getDimensions().z;
            if (y<this.min || y+height>=this.max) return;
            for (let dy=0;dy<height;dy++) {
                if (!object.getMask(0,0,dy)) continue;
                let block=object.getMaterial(0,0,dy);
                if (chunk.getMaterial(x,y+dy,z).isNamed("minecraft:water") && !block.containsWater()) {
                    if (!block.hasProperty(Material.WATERLOGGED)) continue;
                    block=block.withProperty(Material.WATERLOGGED,true);
                }
                chunk.setMaterial(x,y+dy,z,block);
            }
        }
        applyTopLayer(tile,chunk,u,v,minZ,onlyWhereSolid) {
            this.column(tile,chunk,u,v,minZ,true,onlyWhereSolid);
        }
        applySubSurface(tile,chunk,u,v,minZ) {
            this.column(tile,chunk,u,v,minZ,false,false);
        }
        column(tile,chunk,u,v,minZ,top,onlyWhereSolid) {
            const {dimension:d,platform,seed}=this, x=(tile.getX()<<7)|u,y=(tile.getY()<<7)|v;
            const terrain=top ? tile.getTerrain(u,v) : this.sub;
            const height=top ? tile.getHeight(u,v) : tile.getIntHeight(u,v), surface=Math.round(height);
            const water=top ? tile.getWaterLevel(u,v) : surface;
            const lava=water>surface && tile.getBitLayerValue(builtins.get("FloodWithLava"),u,v);
            const pattern=top ? (this.relative ? patternHeight(terrain) : null) : this.subPattern;
            const offset=pattern==null ? 0 : pattern-1-surface;
            const boundary=subsurfaceBoundary(d,x,y,surface,this.steep);
            // Java constrains the top layer only. The subsurface ends at the calculated boundary.
            const max=top ? this.max : 2147483647;
            terrainColumn({height,surface,water,offset,boundary,max,base:Math.max(minZ,this.base)},top,
                (z,level,h,precise,doubleSlab)=>{
                    if (onlyWhereSolid && !chunk.getMaterial(u&15,z,v&15).solid) return;
                    let block;
                    if (level===undefined) block=lava ? Material.STATIONARY_LAVA : Material.STATIONARY_WATER;
                    else {
                        block=terrain.getMaterial(platform,seed,x,y,level,h,!precise);
                        if (doubleSlab && [44,126,182].includes(block.blockType)) block=Material.get(block.blockType-1,block.data);
                    }
                    chunk.setMaterial(u&15,z,v&15,block);
                });
        }
    }
    register(exporting+"WorldPainterChunkFactory",WorldPainterChunkFactory);

    function floorLayers(d) {
        return [...d.getAllLayers(false),...d.getMinimumLayers()].sort((a,b)=>a.compareTo(b));
    }
    function carveFloor(exporter,custom,area,exportedArea,world) {
        const {dimension:d,platform}=exporter, {min,max}=coverLimits(exporter);
        const first=[],second=[],fixups=new ArrayList();
        for (const l of floorLayers(custom)) {
            const type=l.getExporterType();
            if (!implementsPass(type,"first") && !implementsPass(type,"second")) continue;
            const e=l.getExporter(custom,platform,custom.getLayerSettings(l));
            if (e instanceof First) first.push(e);
            if (e instanceof Second && e.getStages().contains(CARVE)) second.push(e);
        }
        const factory=new WorldPainterChunkFactory(custom,null,platform,max);
        let floorTile;
        visitTunnel(exporter,area,world,(chunk,tile,x,y)=>{
            if (!d.getBitLayerValueAt(builtins.get("Void"),x,y))
                factory.applyTopLayer(floorTile,chunk,x&127,y&127,min,true);
        },tile=>{floorTile=custom.getTile(tile.getX(),tile.getY());},(cx,cy)=>{
            if (!first.length) return;
            const chunk=world.getChunkForEditing(cx,cy);
            for (const e of first) e.render(floorTile,chunk);
        });
        for (const e of second) {
            const pending=e.carve(area,exportedArea,world);
            if (pending) fixups.addAll(pending);
        }
        return fixups.length ? fixups : null;
    }
    function visitTunnel(exporter,area,world,visit,beforeChunk,afterChunk) {
        const {dimension:d,layer,helper}=exporter, {bed,max}=coverLimits(exporter);
        const all=d.getLayerSettings(layer)?.isApplyEverywhere();
        const left=area.x>>4,right=(area.x+area.width-1)>>4,top=area.y>>4,bottom=(area.y+area.height-1)>>4;
        for (let tx=left>>3;tx<=right>>3;tx++) for (let ty=top>>3;ty<=bottom>>3;ty++) {
            const tile=d.getTile(tx,ty);
            if (!tile || (!all && !tile.containsOneOf(layer))) continue;
            for (let cx=Math.max(left,tx*8);cx<=Math.min(right,tx*8+7);cx++)
                for (let cy=Math.max(top,ty*8);cy<=Math.min(bottom,ty*8+7);cy++) {
                    if (!world.isChunkPresent(cx,cy)) continue;
                    beforeChunk?.(tile);
                    let chunk;
                    for (let x=cx*16;x<cx*16+16;x++) for (let y=cy*16;y<cy*16+16;y++) {
                        if (!tile.getBitLayerValue(layer,x&127,y&127)) continue;
                        const h=tile.getIntHeight(x&127,y&127);
                        const c=tunnelLevels(helper,x,y,h,bed,max-1);
                        if (!c) continue;
                        chunk ??= world.getChunkForEditing(cx,cy);
                        visit(chunk,tile,x,y,h,c.floor,c.roof,c.lower,c.upper);
                    }
                    afterChunk?.(cx,cy);
                }
        }
    }
    cave.prototype.carve=function(area,exportedArea,world) {
        const {dimension:d,platform,layer}=this, {min,bed,max}=coverLimits(this);
        const custom=layer.getFloorMode()===Tunnel.Mode.CUSTOM_DIMENSION && layer.getFloorDimensionId()!=null && layer.floorDimension(d);
        const mixes=[custom ? null : layer.getFloorMaterial(),layer.getWallMaterial(),layer.getRoofMaterial()];
        const remove=layer.isRemoveWater(),empty=builtins.get("Void"), caps=platform.capabilities;
        let chunk,terrain,water,cx,cy,h,tileWater;
        function start(x,y) {
            terrain=x===cx && y===cy ? h : d.getIntHeightAt(x,y);
            water=x===cx && y===cy ? tileWater : d.getWaterLevelAt(x,y);
            return remove ? Math.max(terrain,water) : terrain;
        }
        const pass=api=>visitTunnel(this,area,world,(c,tile,x,y,height,floor,roof,lower,upper)=>{
            if (d.getBitLayerValueAt(empty,x,y)) return;
            chunk=c;
            cx=x;
            cy=y;
            h=height;
            tileWater=tile.getWaterLevel(x&127,y&127);
            api.prepare?.(x,y);
            tunnelColumn(api,x,y,floor,roof,lower,upper);
        });
        if (mixes.some(Boolean)) pass({
            lining:true,walls:mixes[1]!=null,start,
            set(x,y,z,face) {
                const mix=mixes[face];
                if (mix==null) return;
                const material=mix.getMaterial(0x688b2af137c77e0cn,x,y,z);
                if (z<bed || z>=max || (!remove && z>terrain && z<=water)) return;
                const local=(x>>4)===chunk.getxPos() && (y>>4)===chunk.getzPos();
                const old=local ? chunk.getMaterial(x&15,z,y&15) : world.getMaterialAt(x,y,z);
                if (old.empty || old.insubstantial) return;
                if (local) chunk.setMaterial(x&15,z,y&15,material);
                else world.setMaterialAt(x,y,z,material);
            }
        });
        const seed=d.getSeed(),biomeAt=volumeWriter(custom || d);
        let lava=layer.isFloodWithLava(),biome=layer.getTunnelBiome(),fill,mix;
        const volume=(custom || biome!=null) && (caps.contains(Capability.BIOMES_3D) || caps.contains(Capability.NAMED_BIOMES));
        const fallback=[1,8,9][d.getAnchor().dim];
        switch (layer.getFillMode()) {
            case Tunnel.FillMode.CAVE_AIR: fill=caps.contains(Capability.NAME_BASED)?Material.CAVE_AIR:Material.AIR;break;
            case Tunnel.FillMode.AIR: fill=Material.AIR;break;
            case Tunnel.FillMode.LIGHT: fill=Material.LIGHT;break;
            case Tunnel.FillMode.MIXED_MATERIAL: mix=layer.getFillMaterial();break;
            default: throw new Error("Unsupported tunnel fill mode");
        }
        pass({
            lining:false,min,flood:layer.getFloodLevel(),start,
            prepare:custom ? function(x,y) {
                this.flood=custom.getWaterLevelAt(x,y);
                lava=custom.getBitLayerValueAt(builtins.get("FloodWithLava"),x,y);
                if (volume) {
                    biome=custom.getLayerValueAt(builtins.get("Biome"),x,y);
                    if (biome===255) biome=custom.getAutoBiome(x,y,fallback);
                }
            } : null,
            set(x,y,z,wet,bottom) {
                const material=wet ? (bottom ? (lava?Material.STATIONARY_LAVA:Material.STATIONARY_WATER)
                    : (lava?Material.LAVA:Material.WATER)) : fill ?? mix.getMaterial(seed,x,y,z);
                chunk.setMaterial(x&15,z,y&15,material);
                if (bottom || !volume) return;
                biomeAt(chunk,x,y,z,biome);
            }
        });
        return custom ? carveFloor(this,custom,area,exportedArea,world) : null;
    };
    function tunnelLevels(helper,x,y,h,min,max) {
        let floor=helper.calculateFloorLevel(x,y,h,min,max);
        let roof=helper.calculateRoofLevel(x,y,h,min,max,floor);
        if (roof<=floor) return null;
        const lower=helper.calculateBottomLedgeHeight(x,y), upper=helper.calculateTopLedgeHeight(x,y);
        floor+=lower;
        roof-=upper;
        return roof>floor ? {floor,roof,lower:lower>0,upper:upper>0} : null;
    }
    // Incidental exporters query neighbouring heights as well as the painted column.
    function tunnelSurface({dimension:d,layer,helper},ceiling) {
        const min=d.getMinHeight(),max=d.getMaxHeight(),bed=min+(d.isBottomless()?0:1);
        const view=Object.create(d);
        function levels(x,y,h) {
            return d.getBitLayerValueAt(layer,x,y) && tunnelLevels(helper,x,y,Math.round(h),bed,max-1);
        }
        view.getHeightAt=function(x,y) {
            if (typeof x==="object") return view.getHeightAt(x.x,x.y);
            const h=d.getHeightAt(x,y), c=levels(x,y,h);
            if (ceiling) return Math.fround(min+max-1-(c ? c.roof+1 : h));
            return c ? c.floor : h;
        };
        view.getIntHeightAt=function(x,y,missing=-2147483648) {
            const h=view.getHeightAt(x,y);
            return h===Math.fround(-3.4028234663852886e38) ? missing : Math.min(2147483647,Math.max(-2147483648,Math.round(h)));
        };
        view.getWaterLevelAt=function(x,y) {
            if (ceiling) return min;
            if (typeof x==="object") return view.getWaterLevelAt(x.x,x.y);
            if (!levels(x,y,d.getHeightAt(x,y))) return d.getWaterLevelAt(x,y);
            const flood=layer.getFloodLevel();
            return flood===-2147483648 ? min : flood;
        };
        view.getTile=function(...args) {
            const t=d.getTile(...args);
            if (!t) return null;
            const tile=Object.create(t),ox=t.getX()<<7,oy=t.getY()<<7;
            tile.getHeight=(x,y)=>view.getHeightAt(ox+x,oy+y);
            tile.getIntHeight=(x,y)=>view.getIntHeightAt(ox+x,oy+y);
            return tile;
        };
        return view;
    }
    function invertedTunnelWorld(world,platform) {
        const min=world.getMinHeight(),max=world.getMaxHeight(),mirror=min+max-1;
        return {
            getMinHeight:()=>min,getMaxHeight:()=>max,
            isChunkPresent:(x,y)=>world.isChunkPresent(x,y),
            getMaterialAt(x,y,z) {
                return z<min || z>=max ? Material.AIR : world.getMaterialAt(x,y,mirror-z).invert(platform);
            },
            setMaterialAt(x,y,z,m) {
                if (z>=min && z<max) world.setMaterialAt(x,y,mirror-z,m.invert(platform));
            },
            getHighestNonAirBlock(x,y) {
                const top=world.getHighestNonAirBlock(x,y);
                if (top<0) return -2147483648;
                for (let z=min;z<top;z++) if (world.getMaterialAt(x,y,z)!==Material.AIR) return mirror-z;
                return mirror-top;
            },
            addEntity(x,y,z,entity) {
                const copy=entity.clone(),pos=copy.getPos();
                pos[1]=mirror-pos[1];
                copy.setPos(pos);
                world.addEntity(x,y,mirror-z,copy);
            },
            addTileEntity(x,y,z,tile) {
                if (z>mirror) return;
                const copy=tile.clone();
                copy.setY(mirror-copy.getY());
                world.addTileEntity(x,y,mirror-z,copy);
            }
        };
    }
    tunnelBase.prototype.addFeatures=function(area,exportedArea,world) {
        const {dimension:d,platform,layer}=this,fixups=new ArrayList(),{min,max}=coverLimits(this);
        const Point=types.get("javax.vecmath.Point3i"), Noise=types.get(root+"heightMaps.NoiseHeightMap");
        const custom=layer.getFloorMode()===Tunnel.Mode.CUSTOM_DIMENSION && layer.getFloorDimensionId()!=null && layer.floorDimension(d);
        if (custom) {
            for (const l of floorLayers(custom)) {
                if (!implementsPass(l.getExporterType(),"second")) continue;
                const e=l.getExporter(custom,platform,custom.getLayerSettings(l));
                if (!e.getStages().contains(ADD_FEATURES)) continue;
                const pending=e.addFeatures(area,exportedArea,world);
                if (pending) fixups.addAll(pending);
            }
        }
        for (const ceiling of [false,true]) {
            if (!ceiling && custom) continue;
            const settings=ceiling ? layer.getRoofLayers() : layer.getFloorLayers();
            if (!settings?.length) continue;
            const exporters=Array.from(settings,(s,i)=>{
                const e=s.getLayer().getExporter(tunnelSurface(this,ceiling),platform,null);
                const noise=s.getVariation() ? new Noise(s.getVariation(),i) : null;
                noise?.setSeed(d.getSeed());
                return {s,e,noise};
            });
            const target=ceiling ? invertedTunnelWorld(world,platform) : world;
            visitTunnel(this,area,world,(_chunk,_tile,x,y,_h,floor,roof)=>{
                const z=ceiling ? roof : floor+1, location=new Point(x,y,ceiling ? max+min-1-z : z);
                for (const {s,e,noise} of exporters) {
                    if (z<s.getMinLevel() || z>s.getMaxLevel()) continue;
                    let intensity=s.getIntensity();
                    if (noise) intensity=Math.max(0,Math.min(100,Math.round(intensity+noise.getValue(x,y,z)-noise.getHeight()/2)));
                    if (intensity<=0) continue;
                    const pending=e.apply(location,intensity,exportedArea,target);
                    // WPCore discards inverted fixups.
                    if (!ceiling && pending) fixups.add(pending);
                }
            });
        }
        return fixups.length ? fixups : null;
    };
    const floating=bind(null,"tunnel.FloatingLayerExporter",tunnelBase,["first","second"],features,true,initFloating);
    function volumeWriter(source) {
        const names=new Map();
        return (chunk,x,y,z,biome)=>{
            const a=(x&15)>>2,b=(y&15)>>2;
            if (chunk.is3DBiomesSupported()) chunk.set3DBiome(a,z>>2,b,biome);
            else if (chunk.isNamedBiomesSupported()) {
                let name=names.get(biome);
                if (name==null) {
                    name=modernBiome(biome) ?? Array.from(source.getCustomBiomes() ?? []).find(v=>v.getId()===biome)?.getName();
                    if (name==null) throw new Error("Unregistered biome "+biome);
                    names.set(biome,name);
                }
                chunk.setNamedBiome(a,z>>2,b,name);
            } else throw new Error("Chunk does not support 3D biomes");
        };
    }
    const caneField=globalThis.__caneField;
    delete globalThis.__caneField;
    function initFloating(e) {
        const {layer,dimension:d,platform,helper,outer}=e,{min,max}=coverLimits(e);
        e.factory=new WorldPainterChunkFactory(d,null,platform,outer.getMaxHeight());
        e.cache=new Map();
        e.minimum={
            getRange:()=>[min,max-1],
            getHeight(x,y) {
                if (!outer.getBitLayerValueAt(layer,x,y)) return max;
                const floor=helper.calculateFloorLevel(x,y,outer.getIntHeightAt(x,y),min,max-1);
                return helper.calculateBottomLevel(x,y,min,max-1,floor,helper.getDistanceToWall(x,y));
            }
        };
    }
    function floatingExporters({dimension:d,platform,cache},tile) {
        const key=tile.getX()+","+tile.getY();
        if (!cache.has(key)) {
            const ordered=[...tile.getLayers(),...d.getMinimumLayers()].sort((a,b)=>a.compareTo(b));
            cache.set(key,ordered.filter((l,i)=>(i===0 || ordered[i-1].compareTo(l)!==0) && implementsPass(l.getExporterType(),"first"))
                .map(l=>l.getExporter(d,platform,d.getLayerSettings(l))));
        }
        return cache.get(key);
    }
    floating.prototype.render=function(surface,chunk) {
        const {dimension:d,layer,helper,platform,factory}=this,{min,bed,max}=coverLimits(this);
        const tile=d.getTile(surface.getX(),surface.getY()), exporters=floatingExporters(this,tile);
        const cx=chunk.getxPos(),cy=chunk.getzPos(),ox=(cx&7)<<4,oy=(cy&7)<<4;
        const seed=factory.seed,random=new Random(seed+BigInt(ox*3+oy*5));
        const above=layer.isApplyBiomesAboveGround()?layer.getBiomeHeightAboveGround():0;
        const below=layer.isApplyBiomesBelowGround(),underground=d.getUndergroundBiome() ?? -1;
        const volume=(chunk.is3DBiomesSupported() || chunk.isNamedBiomesSupported()) && (above>0 || below);
        const biomeAt=volumeWriter(d),fallback=[1,8,9][d.getAnchor().dim];
        for (let i=0;i<16;i++) for (let j=0;j<16;j++) {
            const u=ox+i,v=oy+j,x=cx*16+i,y=cy*16+j;
            if (!surface.getBitLayerValue(layer,u,v) || tile.getBitLayerValue(builtins.get("Void"),u,v)) continue;
            const h=tile.getIntHeight(u,v),floor=helper.calculateFloorLevel(x,y,h,bed,max-1);
            const bottom=helper.calculateBottomLevel(x,y,bed,max-1,floor,helper.getDistanceToWall(x,y));
            factory.renderColumn(tile,chunk,u,v,x,y,h,tile.getWaterLevel(u,v),bottom,random);
            if (!volume) continue;
            // FloatingLayerExporter.applyBiomes samples at chunk-local coordinates.
            const height=d.getIntHeightAt(i,j),start=(height-d.getTopLayerDepth(i,j,height))|0;
            let biome=d.getLayerValueAt(builtins.get("Biome"),i,j);
            if (biome===255) biome=d.getAutoBiome(i,j,fallback);
            if (below) for (let z=Math.max(bottom,min);z<Math.min(start,max);z++)
                biomeAt(chunk,i,j,z,underground===-1?biome:underground);
            if (above>0) for (let z=Math.max(start,min);z<Math.min((height+above)|0,max);z++)
                biomeAt(chunk,i,j,z,biome);
        }
        for (const e of exporters) e.render(tile,chunk,this.minimum);
    };
    Tunnel.prototype.getExporterType=function() {return this.getLayerMode()===Tunnel.LayerMode.CAVE ? cave : floating;};
    Tunnel.prototype.getExporter=function(d,p) {
        const type=this.getExporterType();
        return new type(d,p,this,this.getHelper(d));
    };
    function unsupported() { throw new Error("UnsupportedOperationException"); }
    const combined=exporter("CombinedLayer$CombinedLayerExporter",class {
        getClass() {return combined;}
    },["first","second"]);
    Object.assign(combined.prototype,{getStages:both,getLayer:unsupported,render:unsupported,carve:unsupported,addFeatures:unsupported});
    const shared=new combined();
    Combined.prototype.getExporterType=()=>combined;
    Combined.prototype.getExporter=()=>shared;

    const Annotations=types.get(layers+"exporters.AnnotationsExporter");
    Annotations.prototype.addFeatures=function(area,exportedArea,world) {
        if (!this.settings?.isExport()) return null;
        const max=world.getMaxHeight()-1;
        for (let x=area.x;x<area.x+area.width;x++) for (let y=area.y;y<area.y+area.height;y++) {
            const value=this.dimension.getLayerValueAt(this.layer,x,y);
            if (value<=0) continue;
            const height=this.dimension.getIntHeightAt(x,y);
            const existing=world.getMaterialAt(x,y,height+1);
            if (height<max && (existing.veryInsubstantial || existing===Material.ICE))
                world.setMaterialAt(x,y,height+1,Material.WOOLS[value-(value<8?1:0)]);
        }
        return null;
    };
    const Cliff=bind(types.get(layers+"CliffCarver"),"exporters.CliffCarverExporter",AbstractLayerExporter,second,carve);
    Object.assign(Cliff.prototype,{
        getMinCliffHeight() {return this.minCliffHeight ?? 2;},
        setMinCliffHeight(value) {this.minCliffHeight=value|0;},
        carve(area,exportedArea,world) {
            const {dimension:d,platform,layer}=this, f=Math.fround;
            for (let x=area.x;x<area.x+area.width;x++) for (let y=area.y;y<area.y+area.height;y++) {
                if (!d.getBitLayerValueAt(layer,x,y)) continue;
                const h=d.getHeightAt(x,y), terrain=d.getTerrainAt(x,y), seed=d.getSeed();
                const top=Math.max(d.getHeightAt(x-1,y),d.getHeightAt(x,y-1),d.getHeightAt(x+1,y),d.getHeightAt(x,y+1));
                const height=f(top-h);
                if (height<=this.getMinCliffHeight()) continue;
                let replace=true, previous=0;
                for (let z=Math.round(h)+1;z<Math.round(top);z++) {
                    const dz=f(z-h), depth=Math.min(dz,f(height-dz),16);
                    if (depth<=previous) replace=false;
                    previous=depth;
                    Geometry.visitAllOfFilledCircle(depth,(dx,dy)=>{
                        const a=x+dx,b=y+dy;
                        if ((!dx && !dy) || !d.getBitLayerValueAt(layer,a,b)) return;
                        world.setMaterialAt(a,b,z,Material.AIR);
                        if (replace && world.getMaterialAt(a,b,z-1).solid)
                            world.setMaterialAt(a,b,z-1,terrain.getMaterial(platform,seed,a,b,z-1,z-1));
                    });
                }
            }
            return null;
        }
    });

    // Direct exporter calls can target a script-supplied Chunk or MinecraftWorld.
    // Use the same Rust profile as world export, but write through that target.
    function coverLimits({dimension:d,platform:p}) {
        const min=Math.max(d.getMinHeight(),p.minMinHeight), max=Math.min(d.getMaxHeight(),p.maxMaxHeight);
        return {min,max,bed:min+(d.isBottomless()?0:1)};
    }
    function coverColumn(mix,seed,x,y,h,thickness,offset,eighths,smooth,named,limits,read,write) {
        if (thickness<0) {
            for (let z=h;z>=limits.bed && eighths>0;z--,eighths-=8)
                if (!read(z).empty) write(z,mix.getMaterial(seed,x,y,z+offset));
            return;
        }
        for (let z=h+1;z<limits.max && eighths>0;z++,eighths-=8) {
            const existing=read(z), material=mix.getMaterial(seed,x,y,z+offset);
            if (material.empty || (material.veryInsubstantial && !existing.empty && !existing.insubstantial)) continue;
            if (smooth && eighths<8)
                write(z,named ? material.withProperty("layers",eighths) : Material.get(material.blockType,eighths-1));
            else write(z,smooth && material===Material.SNOW_EIGHT_LAYERS ? Material.SNOW_BLOCK : material);
        }
    }
    Object.assign(Cover.prototype,{
        apply(location,intensity,exportedArea,world) {
            if (intensity<=0) return null;
            const {x,y,z}=location, base=world.getMaterialAt(x,y,z-1);
            if (base.empty || base.insubstantial) return null;
            const seed=this.dimension.getSeed(), thickness=this.layer.getThickness();
            this.noise?.setSeed(seed);
            const delta=this.noise ? this.noise.getHeight(x,y)-this.noiseOffset : 0;
            const count=Math.trunc(Math.abs(thickness)+delta);
            coverColumn(this.layer.getMaterial(),seed,x,y,z-1,thickness,0,count*8,false,false,coverLimits(this),
                a=>world.getMaterialAt(x,y,a),(a,m)=>world.setMaterialAt(x,y,a,m));
            return null;
        },
        render(tile,chunk) {
            const {dimension:d,platform,layer}=this, seed=d.getSeed(), limits=coverLimits(this);
            this.noise?.setSeed(seed);
            const mix=layer.getMaterial(), thickness=layer.getThickness(), width=layer.getEdgeWidth();
            const shape=layer.getEdgeShape().name(), tapered=shape!=="SHEER" && Math.abs(thickness)>1;
            const smooth=layer.isSmooth() || mix.getSingleMaterial()===Material.SNOW_EIGHT_LAYERS;
            const profile=coverProfile(shape,thickness,width,smooth), named=platform.capabilities.contains(Capability.NAME_BASED);
            const anchor=mix.getMode().name()==="LAYERED" ? layer.getLayerAnchor().name() : "BEDROCK";
            const ox=chunk.getxPos()<<4, oy=chunk.getzPos()<<4;
            for (let i=0;i<16;i++) for (let j=0;j<16;j++) {
                const x=ox+i,y=oy+j,u=x&127,v=y&127;
                if (!tile.getBitLayerValue(layer,u,v)) continue;
                const h=tile.getIntHeight(u,v);
                if (h<limits.min || h>=limits.max) continue;
                const base=chunk.getMaterial(i,h,j);
                if (base.empty || base.insubstantial) continue;
                const dist=tapered ? d.getDistanceToEdge(layer,x,y,width+1) : Infinity;
                const delta=this.noise ? this.noise.getHeight(x,y)-this.noiseOffset : 0;
                const [whole,partial]=profile(dist,delta);
                let offset=0, eighths=whole*8;
                if (anchor==="TERRAIN") offset=(thickness>0 ? 0 : whole)-h-1;
                if (anchor==="TOP_OF_LAYER") offset=mix.getPatternHeight()-h-1-(thickness>0 ? whole : 0);
                if (thickness>0 && smooth) {
                    const relative=Math.fround(Math.fround(d.getHeightAt(x,y)+partial)-d.getIntHeightAt(x,y));
                    eighths=Math.max(Math.round(relative*8),1);
                }
                coverColumn(mix,seed,x,y,h,thickness,offset,eighths,smooth,named,limits,
                    z=>chunk.getMaterial(i,z,j),(z,m)=>chunk.setMaterial(i,z,j,m));
            }
        }
    });

    const resourceField=__resourceField, pocketField=__pocketField, pocketBackground=__pocketBackground;
    delete globalThis.__resourceField;
    delete globalThis.__pocketField;
    delete globalThis.__pocketBackground;

    // The tile determines the world coordinates even when a supplied chunk
    // has been translated. Both exporters skip Void and protect steep slopes.
    function columns(exporter,tile,chunk,minimum,visit) {
        const {dimension:d,layer}=exporter, steep=d.isCoverSteepTerrain();
        const ox=(chunk.getxPos()&7)<<4, oy=(chunk.getzPos()&7)<<4;
        const tx=tile.getX()<<7, ty=tile.getY()<<7, empty=builtins.get("Void");
        for (let i=0;i<16;i++) for (let j=0;j<16;j++) {
            const u=ox+i,v=oy+j;
            if (tile.getBitLayerValue(empty,u,v)) continue;
            const strength=Math.max(minimum,tile.getLayerValue(layer,u,v));
            if (strength<=0) continue;
            if (strength>15) throw new RangeError("ArrayIndexOutOfBoundsException: "+strength);
            const x=tx|u,y=ty|v,h=tile.getIntHeight(u,v);
            const top=subsurfaceBoundary(d,x,y,h,steep);
            visit(i,j,x,y,h,top,strength);
        }
    }
    const deepOres=new Map(["coal","copper","lapis","iron","gold","redstone","diamond","emerald"]
        .map(key=>["minecraft:"+key+"_ore",Material["DEEPSLATE_"+key.toUpperCase()+"_ORE"]]));
    function initResources(exporter) {
        const {dimension:d,platform}=exporter;
        const settings=exporter.settings ??= Resources.ResourcesExporterSettings.defaultSettings(
            platform,d.getAnchor(),d.getMinHeight(),d.getMaxHeight());
        const materials=Array.from(settings.getMaterials()).filter(m=>settings.getChance(m)>0);
        const seed=BigInt(d.getSeed());
        exporter.materials=materials;
        exporter.field=resourceField(materials.map(m=>({
            name:m.name,seed:BigInt.asIntN(64,seed+BigInt(settings.getSeedOffset(m))),
            min:settings.getMinLevel(m),max:settings.getMaxLevel(m),chance:settings.getChance(m)
        })));
    }
    Resources.prototype.render=function(tile,chunk,minHeightField) {
        const limits=coverLimits(this), nether=this.dimension.getAnchor().dim===1;
        columns(this,tile,chunk,this.settings.getMinimumLevel(),(i,j,x,y,h,top,strength)=>{
            const min=minHeightField==null ? limits.bed : Math.floor(minHeightField.getHeight(x,y));
            const hits=this.field(x,y,min,Math.min(top,limits.max-1),strength);
            for (let k=0;k<hits.length;k+=2) {
                const z=hits[k], material=this.materials[hits[k+1]], existing=chunk.getMaterial(i,z,j);
                const deep=existing.name==="minecraft:deepslate" && deepOres.get(material.name);
                chunk.setMaterial(i,z,j,deep || (nether && material.name==="minecraft:gold_ore" ? Material.NETHER_GOLD_ORE : material));
            }
        });
    };
    function initPockets(exporter) {
        const l=exporter.layer;
        exporter.offset=BigInt((l.getMaterial() ?? l.getTerrain()).hashCode());
        exporter.frequency=l.getFrequency();
        exporter.scale=l.getScale();
    }
    Pockets.prototype.render=function(tile,chunk,minHeightField) {
        const {layer,dimension:d,platform}=this, seed=BigInt(d.getSeed());
        const material=layer.getMaterial(),terrain=layer.getTerrain();
        if (this.seed!==seed) {
            this.field=pocketField(BigInt.asIntN(64,seed+this.offset),this.frequency,this.scale);
            this.seed=seed;
        }
        // Pockets always leave the bottom block untouched, including on
        // bottomless dimensions. A minimum-height field can only raise it.
        const bottom=Math.max(coverLimits(this).min+1,layer.getMinLevel()), ceiling=layer.getMaxLevel();
        columns(this,tile,chunk,0,(i,j,x,y,h,top,strength)=>{
            const min=minHeightField==null ? bottom : Math.max(bottom,Math.floor(minHeightField.getHeight(x,y)));
            for (const z of this.field(x,y,min,Math.min(top,ceiling),strength))
                chunk.setMaterial(i,z,j,material ? material.getMaterial(seed,x,y,z) : terrain.getMaterial(platform,seed,x,y,z,h));
        });
    };
    Pockets.createPreview=function(layer,width,height,scheme,subsurface,platform) {
        const Image=types.get("java.awt.image.BufferedImage"), grey=arguments.length===3;
        const image=new Image(width,height,grey ? Image.TYPE_BYTE_GRAY : Image.TYPE_INT_RGB);
        let pixels;
        if (grey) {
            pixels=pocketBackground(layer.getFrequency(),layer.getScale(),width,height);
        } else {
            const sample=pocketField(0n,layer.getFrequency(),layer.getScale());
            const material=layer.getMaterial(),terrain=layer.getTerrain();
            pixels=new Int32Array(width*height);
            for (let x=0;x<width;x++) {
                // Java uses biasedThresholds[8], which corresponds to intensity 9.
                const hits=sample(x,0,0,height-1,9);
                let cursor=hits.length-1;
                for (let z=0;z<height;z++) {
                    const inside=hits[cursor]===z;
                    if (inside) cursor--;
                    const block=inside && material ? material.getMaterial(0n,x,0,z)
                        : (inside ? terrain : subsurface).getMaterial(platform,0n,x,0,z,height-1);
                    pixels[(height-1-z)*width+x]=scheme.getColour(block);
                }
            }
        }
        image.setRGB(0,0,width,height,pixels,0,width);
        return image;
    };
    for (const type of [Resources,Pockets,Cover]) {
        for (const suffix of ["",","+root+"HeightMap"])
            type.prototype["render("+root+"Tile,org.pepsoft.minecraft.Chunk"+suffix+")"]=type.prototype.render;
    }
    const previewArgs=layers+"pockets.UndergroundPocketsLayer,int,int";
    for (const suffix of ["",","+root+"ColourScheme,"+root+"Terrain,"+root+"Platform"])
        Pockets["createPreview("+previewArgs+suffix+")"]=Pockets.createPreview;

    const exportTrees=__exportTrees, randomSource=__treeRandom;
    delete globalThis.__exportTrees;
    delete globalThis.__treeRandom;
    const sources=new WeakMap();
    class Random {
        constructor(seed) {
            if (seed===undefined) sources.set(this,randomSource(null));
            else this.setSeed(seed);
        }
        getClass() { return Random; }
        setSeed(seed) {
            sources.set(this,randomSource(String(BigInt.asIntN(64,BigInt(seed)))));
            this.gaussian=null;
        }
        nextInt(bound) {
            const next=sources.get(this);
            if (bound===undefined) return next(32);
            bound|=0;
            if (bound<=0) throw new RangeError("bound must be positive");
            if ((bound&(bound-1))===0) return Math.floor(bound*next(31)/2147483648);
            for (;;) {
                const n=next(31), v=n%bound;
                if (n-v+bound-1<=2147483647) return v;
            }
        }
        nextLong() {
            const next=sources.get(this);
            return BigInt.asIntN(64,(BigInt(next(32))<<32n)+BigInt(next(32)));
        }
        nextBoolean() { return !!sources.get(this)(1); }
        nextFloat() { return sources.get(this)(24)/16777216; }
        nextDouble() {
            const next=sources.get(this);
            return (next(26)*134217728+next(27))/9007199254740992;
        }
        nextBytes(bytes) {
            for (let i=0;i<bytes.length;) {
                let n=this.nextInt();
                for (let j=0;j<4 && i<bytes.length;j++,n>>=8) bytes[i++]=n<<24>>24;
            }
        }
        nextGaussian() {
            if (this.gaussian!=null) {
                const value=this.gaussian;
                this.gaussian=null;
                return value;
            }
            for (;;) {
                const a=2*this.nextDouble()-1,b=2*this.nextDouble()-1,s=a*a+b*b;
                if (s>=1 || s===0) continue;
                const scale=Math.sqrt(-2*Math.log(s)/s);
                this.gaussian=b*scale;
                return a*scale;
            }
        }
    }
    register("java.util.Random",Random);

    function blockState(m) {
        const props=Object.entries(m.properties).map(([k,v])=>k+"="+v).join(",");
        return m.name+(props ? "["+props+"]" : "");
    }
    function treeWorld(world,d) {
        const ids=new Map(), states=[], materials=new Map();
        return {
            min:world.getMinHeight(),max:world.getMaxHeight(),
            floor:d.getMinHeight()+(d.isBottomless()?0:1),dimensionMax:d.getMaxHeight(),
            read(x,y,z) {
                const m=world.getMaterialAt(x,y,z);
                if (!ids.has(m)) {
                    ids.set(m,states.length);
                    states.push(blockState(m));
                }
                return ids.get(m);
            },
            lookup:i=>states[i],
            write(x,y,z,state) {
                if (!materials.has(state)) materials.set(state,stateMaterial(state));
                world.setMaterialAt(x,y,z,materials.get(state));
            }
        };
    }
    class TreeType {
        getClass() { return this.constructor; }
        renderTree(x,y,z,strength,world,d,random) {
            const next=sources.get(random);
            if (!next) throw new TypeError("Expected java.util.Random");
            next(0,{...treeWorld(world,d),x,y,z,strength,kind:this.constructor.name,
                leaves:this.leaves==null ? null : blockState(this.leaves)});
        }
    }
    class DeciduousTree extends TreeType {}
    class OakTree extends DeciduousTree {
        constructor(leaves=Material.LEAVES_OAK) { super(); this.leaves=leaves; }
    }
    class BirchTree extends DeciduousTree {
        constructor(leaves=Material.LEAVES_BIRCH) { super(); this.leaves=leaves; }
    }
    class PineTree extends TreeType {}
    class SwampTree extends DeciduousTree {}
    class JungleTree extends TreeType {}
    class Bush extends TreeType {}
    for (const type of [TreeType,DeciduousTree,OakTree,BirchTree,PineTree,SwampTree,JungleTree,Bush])
        register(layers+"trees."+type.name,type);
    const pine=new PineTree(), swamp=new SwampTree(), oak=new OakTree(), birch=new BirchTree();
    const jungleOak=new OakTree(), jungle=new JungleTree(), bush=new Bush();
    singleton("PineForest").prototype.pickTree=()=>pine;
    singleton("SwampLand").prototype.pickTree=()=>swamp;
    singleton("DeciduousForest").prototype.pickTree=rng=>rng.nextInt(10)===0 ? birch : oak;
    singleton("Jungle").prototype.pickTree=rng=>{
        const n=rng.nextInt(20);
        return n===0 ? jungleOak : n<10 ? jungle : bush;
    };
    function treePass(exporter,world,area,point=null,intensity=0) {
        const {layer,dimension:d,settings:s}=exporter, limits=coverLimits(exporter);
        const garden=builtins.get("GardenCategory");
        exportTrees({
            ...treeWorld(world,d),area,point,intensity,seed:BigInt(d.getSeed()),hash:layer.hashCode(),
            base:limits.min,limit:limits.max,layer:layer.constructor.name,swamp:exporter instanceof SwampExporter,
            minimum:s.getMinimumLevel(),chance:s.getTreeChance(),depth:s.getMaxWaterDepth(),
            cap:s.getLayerStrengthCap(),incidence:s.getMushroomIncidence(),threshold:s.getMushroomChance(),
            height:(x,y)=>d.getIntHeightAt(x,y),water:(x,y)=>d.getWaterLevelAt(x,y),
            value:(x,y)=>d.getLayerValueAt(layer,x,y),
            occupied:(x,y)=>d.getLayerValueAt(garden,x,y)!==0
        });
        return null;
    }
    trees.prototype.addFeatures=function(area,exportedArea,world) {
        return treePass(this,world,area);
    };
    trees.prototype.apply=function(location,intensity,exportedArea,world) {
        return treePass(this,world,null,location,intensity);
    };

    const exportPlants=__exportPlants;
    delete globalThis.__exportPlants;
    function plantPass(exporter,area,world,point=null,intensity=0) {
        if (exporter.empty) return null;
        const {dimension:d,platform,layer}=exporter;
        let seed=BigInt(d.getSeed());
        if (point) seed+=BigInt(point.x)+BigInt(point.y)*4099n+BigInt(point.z)*65537n+BigInt(layer.hashCode());
        const disabled=!point && String(types.get("java.lang.System").getProperty("org.pepsoft.worldpainter.enforceBlockRules")).toLowerCase()==="false";
        const farmland=!point && layer.isGenerateFarmland(), check=!point && layer.isOnlyOnValidBlocks();
        let provider=point ? null : layer.getObjectProvider(platform);
        let tile,x,y,h,plant;
        exportPlants({
            area,point,intensity,disabled,seed:BigInt.asIntN(64,seed),min:world.getMinHeight(),max:world.getMaxHeight(),
            tile(tx,ty) {
                tile=d.getTile(tx,ty);
                return tile!=null && tile.hasLayer(layer);
            },
            reset(value) {
                provider ??= layer.getObjectProvider(platform);
                provider.setSeed(BigInt(value));
            },
            height:(u,v)=>tile.getBitLayerValue(layer,u,v) ? tile.getIntHeight(u,v) : null,
            select(a,b,height) {
                x=a; y=b; h=height;
                plant=provider.getObject();
                return plant.isValidFoundation(world,x,y,h,point ? layer.isOnlyOnValidBlocks() : check)?.name() ?? null;
            },
            clear(z) {
                if (z>world.getHighestNonAirBlock(x,y)) return false;
                const m=world.getMaterialAt(x,y,z);
                if (!m.vegetation) return false;
                world.setMaterialAt(x,y,z,m.containsWater() ? Material.STATIONARY_WATER : Material.AIR);
                return true;
            },
            floating(z) {
                const m=world.getMaterialAt(x,y,z);
                return m.containsWater() ? null : m.veryInsubstantial && !m.isNamed("minecraft:lava");
            },
            fit() {
                if (plant.getMaterial(0,0,0).hasProperty(Material.WATERLOGGED)) return true;
                const available=tile.getWaterLevel(x&127,y&127)-h;
                if (available<=0) return false;
                if (plant.getDimensions().z>available) plant=plant.realise(available,platform);
                return plant.getDimensions().z<=available;
            },
            farmland(z) {
                if (world.getMaterialAt(x,y,z).isNamed("minecraft:farmland")) return true;
                if (!(point ? layer.isGenerateFarmland() : farmland)) return false;
                world.setMaterialAt(x,y,z,Material.FARMLAND.withProperty(Material.MOISTURE,4));
                return true;
            },
            render:z=>objects.renderObject(world,d,platform,plant,x,y,z,false)
        });
        return null;
    }
    PlantExporter.prototype.addFeatures=function(area,exportedArea,world) {
        return plantPass(this,exportedArea,world);
    };
    PlantExporter.prototype.apply=function(location,intensity,exportedArea,world) {
        return plantPass(this,exportedArea,world,location,intensity);
    };

    const exportBo2=__exportBo2;
    delete globalThis.__exportBo2;
    const WPObject=types.get(root+"objects.WPObject"), {Placement}=objects;
    const Mirrored=types.get(root+"objects.MirroredObject"), Rotated=types.get(root+"objects.RotatedObject");
    const ArrayList=types.get("java.util.ArrayList");
    contract(exporting+"Fixup",type=>typeof type?.prototype?.fixup==="function");
    const finishFixup=__finishFixup;
    delete globalThis.__finishFixup;
    function finishObject(world,platform,options,settings,object,x,y,z) {
        const o=object.getOffset(), size=object.getDimensions();
        const lo=[x+o.x|0,y+o.y|0,z+o.z|0], hi=lo.map((v,i)=>v+[size.x,size.y,size.z][i]-1|0);
        const min=world.getMinHeight(), max=world.getMaxHeight();
        const skip=new Set(Array.from(options?.getStepsToSkip() ?? [],String));
        const s=settings instanceof JavaExportSettings ? settings : new JavaExportSettings();
        const properties=settings instanceof (types.get(exporting+"BlockBasedExportSettings"));
        const lighting=properties && !skip.has("LIGHTING") && platform.capabilities.contains(Capability.PRECALCULATED_LIGHT);
        const sky=lighting && settings.isCalculateSkyLight(), block=lighting && settings.isCalculateBlockLight();
        const distance=properties && !skip.has("LEAVES") && platform.capabilities.contains(Capability.LEAF_DISTANCES)
            && settings.isCalculateLeafDistance();
        const version=platform.getAttribute(DefaultPlugin.ATTRIBUTE_EXPORT_DATA_VERSION) ?? 0;
        const ids=new Map(), palette=[];
        finishFixup({
            min,max,lo,hi,version,sky,block,distance,removeLeaves:distance && settings.isRemoveFloatingLeaves(),
            modes:s.modes.map(String),flowWater:s.isFlowWater(),flowLava:s.isFlowLava(),
            persistent:s.isMakeAllLeavesPersistent(),removePlants:s.isRemovePlants(),
            read(a,b) {
                const column=new Array(max-min);
                for (let h=min;h<max;h++) {
                    const m=world.getMaterialAt(a,b,h) ?? Material.AIR;
                    let id=ids.get(m);
                    if (id===undefined) {
                        ids.set(m,id=palette.length);
                        const props=Object.entries(m.properties).map(([k,v])=>k+"="+v).join(",");
                        palette.push({state:m.name+(props ? "["+props+"]" : ""),index:m.index ?? -1});
                    }
                    const sun=sky ? world.getSkyLightLevel(a,b,h) : 0;
                    const emitted=block ? world.getBlockLightLevel(a,b,h) : 0;
                    column[h-min]=(id<<8)|(sun<<4)|emitted;
                }
                return column;
            },
            lookup:id=>palette[id],
            write(a,b,h,state,index,old,next) {
                if (state!=null) world.setMaterialAt(a,b,h,index<0 ? stateMaterial(state) : Material.getByCombinedIndex(index));
                if ((old^next)&240) world.setSkyLightLevel(a,b,h,next>>4);
                if ((old^next)&15) world.setBlockLightLevel(a,b,h,next&15);
            },
            mark:(a,b,h)=>world.markForUpdateWorld(a,b,h)
        });
    }
    class WPObjectFixup {
        constructor(object,x,y,z,placement) { Object.assign(this,{object,x,y,z,placement}); }
        getClass() { return WPObjectFixup; }
        fixup(world,d,platform,worldExportSettings,exportSettings) {
            const {object,x,y,z,placement}=this;
            if (!objects.isRoom(world,d,object,x,y,z,placement)) return;
            objects.renderObject(world,d,platform,object,x,y,z);
            const frost=builtins.get("Frost"), painted=d.getBitLayerValueAt(frost,x,y);
            const settings=painted ? null : d.getLayerSettings(frost);
            if (painted || settings?.isApplyEverywhere()) {
                const o=object.getOffset(), size=object.getDimensions();
                new Frost(d,platform,settings).addFeatures({x:x+o.x|0,y:y+o.y|0,width:size.x,height:size.y},null,world);
            }
            finishObject(world,platform,worldExportSettings,exportSettings,object,x,y,z);
        }
    }
    objects.WPObjectFixup=register(layers+"exporters.WPObjectExporter$WPObjectFixup",WPObjectFixup);
    const preparedObjects=new WeakMap();
    function bo2Pass(exporter,area,bounds,world,point=null,intensity=0) {
        const {dimension:d,layer,platform}=exporter, {min,max}=coverLimits(exporter);
        const fixups=new ArrayList();
        let prepared=preparedObjects.get(exporter);
        if (!prepared) preparedObjects.set(exporter,prepared=new WeakSet());
        let provider=point ? null : layer.getObjectProvider(), object, terrain;
        let seed=BigInt(d.getSeed());
        if (point) seed+=BigInt(point.x)+BigInt(point.y)*4099n+BigInt(point.z)*65537n+BigInt(layer.hashCode());
        const attr=key=>object.getAttribute(key);
        exportBo2({
            area,point,intensity,min,max,seed:BigInt.asIntN(64,seed),density:layer.getDensity(),
            gridX:point ? 0 : layer.getGridX(),gridY:point ? 0 : layer.getGridY(),
            radius:point ? 0 : layer.getRandomDisplacement(),
            present:(x,y)=>d.isTilePresent(x,y),
            value:(x,y)=>d.getLayerValueAt(layer,x,y),
            reset(chunkSeed) {
                provider ??= layer.getObjectProvider();
                provider.setSeed(BigInt(chunkSeed));
            },
            select(x,y) {
                object=provider.getObject();
                const variation=attr(WPObject.ATTRIBUTE_Y_VARIATION);
                terrain=attr(WPObject.ATTRIBUTE_HEIGHT_MODE)===WPObject.HEIGHT_MODE_TERRAIN;
                return {
                    variation,base:terrain ? (point ? point.z : d.getIntHeightAt(x,y)+1|0) : 0,
                    offset:attr(WPObject.ATTRIBUTE_VERTICAL_OFFSET),
                    both:attr(WPObject.ATTRIBUTE_RANDOM_ROTATION),
                    mirror:attr(WPObject.ATTRIBUTE_RANDOM_MIRRORING_ONLY),
                    rotate:attr(WPObject.ATTRIBUTE_RANDOM_ROTATION_ONLY)
                };
            },
            // Bit 0 allows land (including submerged), bit 1 allows floating.
            eligibility(x,y,z) {
                if (point) {
                    const m=world.getMaterialAt(x,y,z);
                    const below=z>min ? world.getMaterialAt(x,y,z-1) : Material.AIR;
                    return Number((attr(WPObject.ATTRIBUTE_SPAWN_IN_LAVA) && m.isNamed("minecraft:lava"))
                        || (attr(WPObject.ATTRIBUTE_SPAWN_IN_WATER) && m.isNamed("minecraft:water"))
                        || (below.veryInsubstantial ? !attr(WPObject.ATTRIBUTE_NEEDS_FOUNDATION) : attr(WPObject.ATTRIBUTE_SPAWN_ON_LAND)));
                }
                if ((terrain || z>d.getIntHeightAt(x,y)) && d.getWaterLevelAt(x,y)>=z) {
                    const lava=d.getBitLayerValueAt(builtins.get("FloodWithLava"),x,y);
                    return Number(attr(lava ? WPObject.ATTRIBUTE_SPAWN_IN_LAVA : WPObject.ATTRIBUTE_SPAWN_IN_WATER))
                        | (attr(lava ? WPObject.ATTRIBUTE_SPAWN_ON_LAVA : WPObject.ATTRIBUTE_SPAWN_ON_WATER)<<1);
                }
                const below=z>world.getMinHeight() ? world.getMaterialAt(x,y,z-1) : Material.AIR;
                return Number(below.veryInsubstantial ? !attr(WPObject.ATTRIBUTE_NEEDS_FOUNDATION) : attr(WPObject.ATTRIBUTE_SPAWN_ON_LAND));
            },
            place(x,y,z,floating,axis,steps) {
                if (axis) object=new Mirrored(object,axis===2,platform);
                if (steps) object=new Rotated(object,steps,platform);
                if (floating) z=d.getWaterLevelAt(x,y)+1|0;
                const placement=floating ? Placement.FLOATING : Placement.ON_LAND;
                if (!objects.isSane(object,x,y,z,point ? world.getMinHeight() : min,point ? world.getMaxHeight() : max)) return;
                if (!prepared.has(object)) {
                    object.prepareForExport(d);
                    prepared.add(object);
                }
                if (!objects.isRoom(world,d,object,x,y,z,placement)) return;
                const size=object.getDimensions(), o=object.getOffset(), left=x+o.x|0, top=y+o.y|0;
                if (left<bounds.x || top<bounds.y || (left+size.x-1|0)>(bounds.x+bounds.width-1|0)
                        || (top+size.y-1|0)>(bounds.y+bounds.height-1|0)) {
                    fixups.push(new WPObjectFixup(object,x,y,z,placement));
                } else objects.renderObject(world,d,platform,object,x,y,z);
            }
        });
        return point ? fixups[0] ?? null : fixups;
    }
    Bo2.prototype.addFeatures=function(area,exportedArea,world) {
        try { return bo2Pass(this,area,exportedArea,world); }
        catch (e) { throw new Error(e.message+" (layer: "+this.layer.getName()+")",{cause:e}); }
    };
    Bo2.prototype.apply=function(location,intensity,exportedArea,world) {
        return bo2Pass(this,null,exportedArea,world,location,intensity);
    };

    const paintRiver=__paintRiver;
    delete globalThis.__paintRiver;
    const riverMaterials=[Material.AIR,Material.STATIONARY_WATER,Material.GRASS_BLOCK,Material.GRAVEL,Material.CLAY,Material.STONE];
    const riverBlocks=new WeakMap();
    River.prototype.addFeatures=function(area,exportedArea,world) {
        const {dimension:d,layer}=this, lava=builtins.get("FloodWithLava");
        paintRiver({
            area,min:coverLimits(this).min,seed:BigInt(d.getSeed()),
            painted:(x,y)=>d.getBitLayerValueAt(layer,x,y),
            surface:(x,y)=>d.getIntHeightAt(x,y),
            water:(x,y)=>d.getWaterLevelAt(x,y),
            lava:(x,y)=>d.getBitLayerValueAt(lava,x,y),
            flooded:(x,y)=>d.getFloodedCount(x,y,1,false),
            distance:(x,y,limit)=>d.getDistanceToEdge(layer,x,y,limit),
            read(x,y,z) {
                const m=world.getMaterialAt(x,y,z);
                let flags=riverBlocks.get(m);
                if (!flags) {
                    flags={water:m.isNamed("minecraft:water"),ice:m.isNamed("minecraft:ice"),
                        empty:m.empty,veryInsubstantial:m.veryInsubstantial};
                    riverBlocks.set(m,flags);
                }
                return flags;
            },
            write:(x,y,z,index)=>world.setMaterialAt(x,y,z,riverMaterials[index])
        });
        return null;
    };

    const paintFrost=__paintFrost, carveVoid=__carveVoid;
    delete globalThis.__paintFrost;
    delete globalThis.__carveVoid;
    const frostBlocks=new WeakMap();
    function frostBlock(material) {
        let flags=frostBlocks.get(material);
        if (!flags) {
            flags={
                empty:material.empty,
                insubstantial:material.insubstantial,
                freezes:(material.isNamed("minecraft:water") && material.getProperty(Material.LAYERS,0)===0)
                    || (material.containsWater() && material.insubstantial),
                supports:material.canSupportSnow,
                canopy:material.leafBlock || material.sustainsLeaves,
                replaceable:material===Material.GRASS || material===Material.FERN || material===Material.SNOW
            };
            frostBlocks.set(material,flags);
        }
        return flags;
    }
    Frost.prototype.addFeatures=function(area,exportedArea,world) {
        const {dimension:d,settings,layer}=this, {min,max}=coverLimits(this);
        if (types.get("java.lang.System").getProperty("org.pepsoft.worldpainter.noSnowOn","").trim())
            throw new Error("IllegalArgumentException: The org.pepsoft.worldpainter.noSnowOn property is no longer supported; please let the author know if you need it");
        paintFrost({
            area,min,max,everywhere:settings.isFrostEverywhere(),mode:settings.getMode(),underTrees:settings.isSnowUnderTrees(),
            painted:(x,y)=>d.getBitLayerValueAt(layer,x,y),
            highest:(x,y)=>world.getHighestNonAirBlock(x,y),
            height:(x,y)=>d.getHeightAt(x,y),
            surface:(x,y)=>d.getIntHeightAt(x,y),
            nearby:(x,y)=>d.getBitLayerCount(layer,x,y,1),
            read:(x,y,z)=>frostBlock(world.getMaterialAt(x,y,z)),
            write(x,y,z,name,n) {
                let block=Material[name];
                if (name==="layers") {
                    if (n<1 || n>8) throw new Error("IllegalArgumentException: layers "+n);
                    const previous=world.getMaterialAt(x,y,z);
                    if (previous.isNamed("minecraft:snow")) n=Math.max(n,previous.getProperty(Material.LAYERS));
                    block=Material.SNOW.withProperty(Material.LAYERS,n);
                }
                world.setMaterialAt(x,y,z,block);
            }
        });
        return null;
    };
    Void.prototype.carve=function(area,exportedArea,world) {
        const {dimension:d,layer}=this, min=world.getMinHeight();
        carveVoid({
            area,min,seed:BigInt(d.getSeed()),inverted:d.getAnchor().invert,
            painted:(x,y)=>d.getBitLayerValueAt(layer,x,y),
            distance:(x,y)=>d.getDistanceToEdge(layer,x,y,2),
            height:(x,y)=>d.getHeightAt(x,y),
            highest:(x,y)=>world.getHighestNonAirBlock(x,y),
            fluid(x,y,z) {
                const m=world.getMaterialAt(x,y,z);
                return m.isNamed("minecraft:water") ? true : m.isNamed("minecraft:lava") ? false : null;
            },
            clear(x,y,depth) {
                for (let i=0;i<depth;i++) world.setMaterialAt(x,y,min+i,Material.AIR);
            },
            spill(x,y,z,water) {
                world.setMaterialAt(x,y,z,water ? Material.FLOWING_WATER : Material.FLOWING_LAVA);
                const falling=water ? Material.FALLING_WATER : Material.FALLING_LAVA;
                while (--z>=min) world.setMaterialAt(x,y,z,falling);
            }
        });
        return null;
    };
    // SecondPassLayerExporter supplies no-op methods for unused stages.
    for (const type of [Void,Cliff]) type.prototype.addFeatures=()=>null;
    for (const type of [Frost,River,Annotations,Bo2,PlantExporter,trees]) type.prototype.carve=()=>null;
    for (const type of [Void,Cliff,Frost,River,Annotations,Bo2,PlantExporter,trees]) type.prototype.render=()=>null;
};
