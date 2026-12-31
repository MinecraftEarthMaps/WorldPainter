// SPDX-License-Identifier: GPL-3.0-or-later
// Keep Java collections and layer identities live in script space. Rust
// constructs the actual tile factory theme and evaluates its layer caches.
globalThis.__themes=function(call,Terrain,HashMap,ArrayList,wrapLayer,dimensionIds,newTile,{nativeTree,HeightTransform,HeightFilter,ThemeFilter,Rectangle,tileCache,AbstractHeightMap,mapRows,restoreMap,ConstantHeightMap,NoiseHeightMap,SumHeightMap,
    ProductHeightMap,MaximisingHeightMap,NinePatchHeightMap,DisplacementHeightMap},
    {GroundCoverLayer,MixedMaterial,Material,Color,worldObjects,Anchor,applyCompiledTheme,lavaLayer}) {
    function compare(a,b) {
        if (a==null || b==null) throw new TypeError("Null TreeMap key");
        return a.compareTo ? a.compareTo(b) : a<b ? -1 : a>b ? 1 : 0;
    }
    class TreeMap extends HashMap {
        entries() { return Array.from(super.entries()).sort((a,b)=>compare(a[0],b[0])).values(); }
        [Symbol.iterator]() { return this.entries(); }
        keys() { return Array.from(this,pair=>pair[0]).values(); }
        values() { return ArrayList.from(this,pair=>pair[1]); }
        firstKey() {
            if (this.isEmpty()) throw new Error("No such element");
            return this.keys().next().value;
        }
        lastKey() {
            if (this.isEmpty()) throw new Error("No such element");
            return Array.from(this.keys()).at(-1);
        }
        headMap(key) { return new TreeMap(Array.from(this).filter(([k])=>compare(k,key)<0)); }
        tailMap(key) { return new TreeMap(Array.from(this).filter(([k])=>compare(k,key)>=0)); }
    }
    class Theme {}
    const map=(items,fn)=>items==null?null:Array.from(items,fn);
    const clamp=(lo,value,hi)=>Math.max(lo,Math.min(value,hi));
    const frost=()=>globalThis.org.pepsoft.worldpainter.layers.Frost.INSTANCE;
    class SimpleTheme extends Theme {
        constructor(seed,water,ranges,layers,min,max,randomise,beaches) {
            super();
            this.setSeed(seed);
            this.water=water|0;
            this.discrete=null;
            this.layers=null;
            this.ranges=null;
            this.table=null;
            if (arguments.length===7) {
                // Legacy Terrain[] constructor.
                this.min=layers|0;
                this.max=ranges.length;
                this.table=Array.from(ranges,t=>t ?? Terrain.BARE_GRASS);
                this.setMinMaxHeight(this.min,min,HeightTransform.IDENTITY);
                this.randomise=!!max;
                this.beaches=!!randomise;
            } else {
                this.min=min|0;
                this.max=max|0;
                this.setTerrainRanges(ranges);
                this.setLayerMap(layers);
                this.randomise=!!randomise;
                this.beaches=!!beaches;
            }
        }
        static createSingleTerrain(terrain,min,max,water) {
            return new SimpleTheme(0n,water,new TreeMap([[min-1,terrain]]),null,min,max,false,false);
        }
        static createDefault(terrain,min,max,water,randomise=false,beaches=true) {
            const line=n=>water+Math.trunc(n*Math.min(max,320)/128);
            const ranges=new TreeMap([[min-1,terrain],[line(32),Terrain.PERMADIRT],
                [line(48),Terrain.STONE_MIX],[line(80),Terrain.DEEP_SNOW]]);
            const layers=new HashMap([[new HeightFilter(min,max,line(64),max,true),frost()]]);
            return new SimpleTheme(0n,water,ranges,layers,min,max,randomise,beaches);
        }
        getMinHeight() { return this.min; }
        getMaxHeight() { return this.max; }
        getSeed() { return this.seed; }
        setSeed(seed) { this.seed=BigInt.asIntN(64,BigInt(seed)); this.compiled=new Map(); }
        getWaterHeight() { return this.water; }
        setWaterHeight(v) { this.water=v|0; this.compiled.clear(); }
        isRandomise() { return this.randomise; }
        setRandomise(v) { this.randomise=!!v; this.compiled.clear(); }
        isBeaches() { return this.beaches; }
        setBeaches(v) { this.beaches=!!v; this.compiled.clear(); }
        getTerrainRanges() { return this.ranges; }
        setTerrainRanges(ranges) {
            if (ranges==null || ranges.isEmpty()) throw new Error("terrainRanges may not be null or empty");
            for (const [k,t] of ranges) if (k==null || t==null) throw new Error("Null terrain range");
            const first=ranges.firstKey();
            if (first>=this.min) ranges.put(this.min-1,ranges.remove(first));
            this.ranges=ranges;
            this.table=null;
            this.compiled.clear();
        }
        getLayerMap() { return this.layers; }
        setLayerMap(layers) { this.layers=layers; this.compiled.clear(); }
        getDiscreteValues() { return this.discrete; }
        setDiscreteValues(values) { this.discrete=values; this.compiled.clear(); }
        setMinMaxHeight(min,max,transform) {
            min|=0; max|=0;
            if (min===this.min && max===this.max && transform.isIdentity()) return;
            if (max<=min || max-min>65536) throw new RangeError("Invalid height range");
            const oldMin=this.min,oldMax=this.max;
            const extend=(v,offset=0)=>{
                if (v<oldMin) return min-1;
                if (v===oldMin) return min;
                if (v===oldMax-offset) return max-offset;
                if (v>oldMax-offset) return max-offset+1;
                return clamp(min,transform.transformHeight(v),max-offset);
            };
            this.min=min;
            this.max=max;
            this.setWaterHeight(clamp(min,transform.transformHeight(this.water),max-1));
            if (this.ranges) {
                this.setTerrainRanges(new TreeMap(map(this.ranges,([k,t])=>[extend(k,1),t])));
            } else {
                const old=this.table;
                this.table=Array.from({length:max-min},(_,i)=>old[clamp(0,i+min-oldMin,old.length-1)]);
            }
            if (this.layers) this.setLayerMap(new HashMap(map(this.layers,([f,l])=>[
                f instanceof HeightFilter ? new HeightFilter(min,max,extend(f.getStartHeight()),
                    extend(f.getStopHeight()),f.isFeather()) : f,l])));
        }
        clone() {
            const copy=Object.assign(Object.create(SimpleTheme.prototype),this,{compiled:new Map()});
            if (this.ranges) copy.ranges=new TreeMap(this.ranges);
            if (this.table) copy.table=this.table.slice();
            if (this.layers) copy.layers=new HashMap(this.layers);
            return copy;
        }
        definition() {
            return {min:this.min,max:this.max,seed:String(this.seed),water:this.water,randomise:this.randomise,beaches:this.beaches,
                ranges:map(this.ranges,([z,t])=>[z,t.name()]),table:map(this.table,t=>t.name()),
                layers:map(this.layers,([f,l])=>[f===ThemeFilter.EVERYWHERE?null:[f.getStartHeight(),f.getStopHeight(),f.isFeather()],l.index]),
                discrete:map(this.discrete,([l,value])=>[l.index,value])};
        }
        compiledId(world) {
            if (!this.compiled.has(world)) this.compiled.set(world,__lease(call("compileTheme",world,this.definition()),5));
            return this.compiled.get(world)();
        }
        apply(tile,x,y) {
            applyCompiledTheme(tile,x,y,this);
        }
        static restore(data) {
            if (!data) return null;
            const theme=Object.create(SimpleTheme.prototype);
            theme.setSeed(data.seed);
            for (const k of ["water","min","max","randomise","beaches"]) theme[k]=data[k];
            theme.ranges=data.ranges?new TreeMap(map(data.ranges,([z,t])=>[z,Terrain.valueOf(t)])):null;
            theme.table=map(data.table,Terrain.valueOf);
            theme.layers=data.layers?new HashMap(map(data.layers,([f,l])=>[
                f?new HeightFilter(data.min,data.max,...f):ThemeFilter.EVERYWHERE,wrapLayer(l)])):null;
            theme.discrete=data.discrete?new HashMap(map(data.discrete,([l,n])=>[wrapLayer(l),n])):null;
            return theme;
        }
    }
    // TileFactoryFactory and FancyTheme each create a separate Random.
    // Keep nextLong results as signed 64-bit values across the script bridge.
    const offsets=seed=>call("fancyOffsets",String(BigInt.asIntN(64,BigInt(seed)))).map(BigInt);
    function snowLayer() {
        const layer=new GroundCoverLayer("Mountain Snow",MixedMaterial.create("Deep Snow",Material.SNOW_BLOCK),Color.WHITE);
        layer.setThickness(5);
        layer.setEdgeWidth(15);
        layer.setEdgeShape(GroundCoverLayer.EdgeShape.SMOOTH);
        return layer;
    }
    class FancyTheme extends Theme {
        constructor(min,max,water,height,base) {
            super();
            const [temp,humidity,forest]=offsets(height?.getSeed() ?? call("randomSeed"));
            this.setMinMaxHeight(min,max);
            this.setWaterHeight(water);
            this.desert=(this.water+20)|0;
            this.rocky=Math.fround(1.5);
            this.height=height;
            this.temperature=new SumHeightMap(new NoiseHeightMap(60,10,2,temp),new ConstantHeightMap(-20));
            this.humidity=new NoiseHeightMap(100,10,2,humidity);
            this.forest=new NoiseHeightMap(1,1,3,forest);
            this.noise=new SumHeightMap(new ConstantHeightMap(-5),new NoiseHeightMap(10,1,3));
            this.base=base;
            this.dirt=Terrain.CUSTOM_1;
            this.stone=Terrain.CUSTOM_2;
            this.snow=snowLayer();
            this.compiled=new Map();
        }
        getClass() { return this.constructor; }
        getMinHeight() { return this.min; }
        getMaxHeight() { return this.max; }
        setMinMaxHeight(min,max) { this.min=min|0; this.max=max|0; }
        getWaterHeight() { return this.water; }
        setWaterHeight(z) { this.water=z|0; }
        getSeed() { return this.humidity.getSeed(); }
        setSeed(seed) { this.humidity.setSeed(seed); this.temperature.setSeed(seed); }
        getRockySlope() { return this.rocky; }
        setRockySlope(n) { this.rocky=Math.fround(n); }
        getDesertMaxHeight() { return this.desert; }
        setDesertMaxHeight(n) { this.desert=n|0; }
        getBaseTerrain() { return this.base; }
        setBaseTerrain(t) { this.base=t; }
        clone() {
            // FancyTheme.clone shares the temperature and random noise maps.
            return Object.assign(Object.create(Object.getPrototypeOf(this)),this,{
                compiled:new Map(),forest:this.forest.clone(),height:this.height?.clone() ?? null,humidity:this.humidity.clone()
            });
        }
        definition(factoryMap) {
            const maps=[this.height,this.humidity,this.temperature,this.forest,this.noise];
            return {fancy:true,min:this.min,max:this.max,water:this.water,rocky:this.rocky,desert:this.desert,
                snow:this.snow.index,terrain:[this.base,this.dirt,this.stone].map(t=>t.name()),
                dimension:this.dimension?.getAnchor() ?? null,
                ...(factoryMap ? mapRows(factoryMap,maps) : {maps:maps.map(m=>m?.nativeId() ?? null)})};
        }
        compiledId(world) {
            // apply() may run for every column. Only cross the bridge to
            // recompile when the input maps or painting settings changed.
            const cached=this.compiled.get(world);
            if (cached && cached.base===this.base && cached.dirt===this.dirt &&
                cached.stone===this.stone && cached.snow===this.snow &&
                cached.water===this.water && cached.desert===this.desert &&
                cached.maps[0]===(this.height?.nativeId() ?? null) &&
                cached.maps[1]===this.humidity.nativeId() && cached.maps[2]===this.temperature.nativeId() &&
                cached.maps[3]===this.forest.nativeId() && cached.maps[4]===this.noise.nativeId()) return cached.lease();
            const data=this.definition();
            const lease=__lease(call("compileFancy",world,data),5);
            this.compiled.set(world,{lease,maps:data.maps,water:this.water,desert:this.desert,
                base:this.base,dirt:this.dirt,stone:this.stone,snow:this.snow});
            return lease();
        }
        apply(tile,x,y) {
            applyCompiledTheme(tile,x,y,this);
        }
        static restore(data,factory) {
            const theme=Object.create(data.dimension ? FancyPostGenerationTheme.prototype : FancyTheme.prototype);
            const maps=restoreMap(data.rows,true);
            if (factory) factory.map=maps[data.root];
            [theme.height,theme.humidity,theme.temperature,theme.forest,theme.noise]=data.maps.map(i=>i==null?null:maps[i]);
            [theme.base,theme.dirt,theme.stone]=data.terrain.map(Terrain.valueOf);
            for (const k of ["min","max","water","desert","rocky"]) theme[k]=data[k];
            theme.snow=wrapLayer(data.snow);
            if (data.dimension) theme.dimension=worldObjects.get(factory.world).getDimension(Anchor.from(data.dimension));
            theme.compiled=new Map();
            return theme;
        }
    }
    for (const name of ["Height","Humidity","Temperature","Forest"]) {
        const key=name.toLowerCase();
        FancyTheme.prototype["get"+name+"Map"]=function() { return this[key]; };
        FancyTheme.prototype["set"+name+"Map"]=function(m) { this[key]=m; };
    }
    function mountainTerrain(name,material) {
        const found=Terrain.getConfiguredValues().find(t=>t.getName()===name);
        if (found) return found;
        const mix=new MixedMaterial(name,[new MixedMaterial.Row(material,750,1),
            new MixedMaterial.Row(Material.GRAVEL,250,1)],1,null,1);
        for (let i=0;i<Terrain.CUSTOM_TERRAIN_COUNT;i++) {
            if (Terrain.isCustomMaterialConfigured(i)) continue;
            Terrain.setCustomMaterial(i,mix);
            return Terrain.getCustomTerrain(i);
        }
        throw new Error("No empty custom terrain slots available");
    }
    class FancyPostGenerationTheme extends FancyTheme {
        constructor(d,base) {
            super(d.getMinHeight(),d.getMaxHeight(),d.getTileFactory().getWaterHeight(),null,base);
            this.dimension=d;
        }
        install() {
            const layers=this.dimension.getCustomLayers();
            this.snow=layers.find(l=>l instanceof GroundCoverLayer && l.getName()==="Mountain Snow");
            if (!this.snow) {
                this.snow=snowLayer();
                layers.add(this.snow);
                this.dimension.setCustomLayers(layers);
            }
            this.dirt=mountainTerrain("Mountain Dirt/Gravel",Material.DIRT);
            this.stone=mountainTerrain("Mountain Stone/Gravel",Material.STONE);
        }
    }
    class TileFactory {}
    class AbstractTileFactory extends TileFactory {
        getTile(x,y) {
            // QuickJS has weak references but no SoftReference. Keep recent
            // tiles warm and preserve identity while callers hold older tiles.
            this.refs ??= new Map();
            this.recent ??= new Map();
            const key=(x|0)+","+(y|0);
            let tile=this.refs.get(key)?.deref();
            if (!tile) {
                tile=this.createTile(x,y);
                this.refs.set(key,new WeakRef(tile));
            }
            this.recent.delete(key);
            this.recent.set(key,tile);
            if (this.recent.size>64) this.recent.delete(this.recent.keys().next().value);
            return tile;
        }
    }
    class HeightMapTileFactory extends AbstractTileFactory {
        constructor(seed,map,min,max,lava,theme) {
            super();
            this.map=map;
            this.min=min|0;
            this.max=max|0;
            this.lava=!!lava;
            this.theme=theme;
            this.setSeed(seed);
        }
        getClass() { return this.constructor; }
        getMinHeight() { return this.min; }
        getMaxHeight() { return this.max; }
        getSeed() { return this.seed; }
        setSeed(seed) {
            const theme=this.getTheme();
            this.seed=BigInt.asIntN(64,BigInt(seed));
            if (this.invoke) {
                this.invoke("factorySeed",String(this.seed));
                if (this.map?.reload) this.map.reload(this.invoke("factoryHeights").index);
            }
            this.map?.setSeed(this.seed);
            theme.setSeed(this.seed);
        }
        getTheme() {
            if (!this.theme) {
                const data=this.invoke("factoryTheme");
                this.theme=data.fancy ? FancyTheme.restore(data,this) : SimpleTheme.restore(data);
                this.snapshot=JSON.stringify(this.theme.definition(this.map));
            }
            return this.theme;
        }
        setTheme(theme) {
            if (!(theme instanceof Theme)) throw new TypeError("Expected Theme");
            theme.setMinMaxHeight(this.min,this.max,HeightTransform.IDENTITY);
            this.theme=theme;
        }
        getWaterHeight() { return this.getTheme().getWaterHeight(); }
        setWaterHeight(water) { this.getTheme().setWaterHeight(water); }
        isFloodWithLava() { return this.lava; }
        getHeightMap() {
            if (this.fancy && !this.theme) this.getTheme();
            if (!this.map) {
                const rows=this.invoke("factoryMapRows");
                if (rows) {
                    this.map=restoreMap(rows);
                    this.mapSnapshot=JSON.stringify(mapRows(this.map));
                } else {
                    this.map=tileCache(this.invoke("factoryHeights"));
                    this.map.setSeed(this.seed);
                }
            }
            return this.map;
        }
        transform(transform) { this.setHeightMap(transform.transform(this.getHeightMap())); }
        setHeightMap(map) {
            if (this.fancy && !this.theme) this.getTheme();
            if (!(map instanceof AbstractHeightMap)) throw new TypeError("Expected HeightMap");
            this.map=map;
        }
        setMinMaxHeight(min,max,transform) {
            min|=0; max|=0;
            const theme=this.getTheme();
            theme.setMinMaxHeight(min,max,transform);
            if (!transform.isIdentity()) this.setHeightMap(transform.transformHeightMap(this.getHeightMap()));
            this.min=min;
            this.max=max;
            this.invoke?.("factoryResize",[min,max]);
        }
        getBaseHeight() { return this.getHeightMap().getBaseHeight(); }
        getExtent() {
            const r=this.getHeightMap().getExtent();
            if (!r) return null;
            const x=r.x>>7,y=r.y>>7;
            return new Rectangle(x,y,((r.x+r.width-1)>>7)-x+1,((r.y+r.height-1)>>7)-y+1);
        }
        isTilePresent(x,y) { return this.getExtent()?.contains(x,y) ?? true; }
        createTile(x,y) {
            const world=this.world ?? call("tileRegistry");
            const theme=this.getTheme(), map=this.getHeightMap();
            const water=theme.getWaterHeight();
            if (nativeTree(map) && (theme.apply===SimpleTheme.prototype.apply || theme.apply===FancyTheme.prototype.apply)) {
                return newTile(world,x,y,this.min,this.max,map.nativeId(),theme.compiledId(world),water,this.lava);
            }
            // Script callbacks can change the factory, so read its map and
            // theme afresh for each column, as HeightMapTileFactory does.
            const tile=newTile(world,x,y,this.min,this.max), maxZ=this.max-1;
            tile.inhibitEvents();
            try {
                for (let u=0;u<128;u++) for (let v=0;v<128;v++) {
                    const z=Math.fround(this.getHeightMap()["getHeight(int,int)"]((x<<7)+u,(y<<7)+v));
                    tile.setHeight(u,v,Math.max(this.min,Math.min(maxZ,z)));
                    tile.setWaterLevel(u,v,water);
                    if (this.lava) tile.setBitLayerValue(lavaLayer(),u,v,true);
                    this.getTheme().apply(tile,u,v);
                }
                return tile;
            } finally {
                tile.releaseEvents();
            }
        }
        applyTheme(tile,x,y) { this.getTheme().apply(tile,x,y); }
        flush() {
            if (this.map && !nativeTree(this.map)) {
                throw new TypeError("Cannot serialise a tile factory with a scripted HeightMap");
            }
            if (this.theme instanceof FancyTheme) {
                const data=this.theme.definition(this.getHeightMap()), snapshot=JSON.stringify(data);
                if (snapshot!==this.snapshot) {
                    this.invoke("factorySetFancy",data);
                    this.snapshot=snapshot;
                }
                return;
            }
            if (this.map && !this.map.reload) {
                const rows=mapRows(this.map), snapshot=JSON.stringify(rows);
                if (rows.some(row=>row.node.kind==="Bitmap")) {
                    this.invoke("factoryRaster",this.map.nativeId());
                    this.mapSnapshot=undefined;
                } else if (snapshot!==this.mapSnapshot) {
                    this.invoke("factorySetMap",rows);
                    this.mapSnapshot=snapshot;
                }
            }
            if (!this.theme) return;
            const data=this.theme.definition(), snapshot=JSON.stringify(data);
            if (snapshot!==this.snapshot) {
                this.invoke("factorySetTheme",data);
                this.snapshot=snapshot;
            }
        }
    }
    class TileFactoryFactory {
        static createFancyTileFactory(seed,terrain,min,max,base,water,lava,range,scale) {
            const [a,b,c,d,e,f]=offsets(seed);
            const ocean=new ConstantHeightMap("Ocean Floor",(water-22)|0);
            const patch=new NinePatchHeightMap("Continent",0,500,50,(base-water+22)|0);
            const hills=new ProductHeightMap("Hills",new NoiseHeightMap(1,10,1,a),
                new NoiseHeightMap(Math.fround(range),scale,2,b));
            const continent=new SumHeightMap(new SumHeightMap(ocean,patch),hills);
            const limit=new NinePatchHeightMap(0,500,200,1);
            const peaks=new ProductHeightMap(new ProductHeightMap(new NoiseHeightMap(1,10,1,c),limit),
                new NoiseHeightMap(256,5,5,d));
            const mountains=new DisplacementHeightMap("Mountains",peaks,
                new NoiseHeightMap(Math.fround(Math.PI*2),2.5,1,e),new NoiseHeightMap(25,2.5,1,f));
            const map=new MaximisingHeightMap(continent,mountains);
            // WPCore uses DEFAULT_WATER_LEVEL and false here, regardless of the arguments.
            return new HeightMapTileFactory(seed,map,min,max,false,new FancyTheme(min,max,62,map,terrain));
        }
        static createFlatTileFactory(seed,terrain,min,max,height,water,lava,beaches) {
            return new HeightMapTileFactory(seed,new ConstantHeightMap(height),min,max,lava,
                SimpleTheme.createDefault(terrain,min,max,water,false,beaches));
        }
        static createNoiseTileFactory(seed,terrain,min,max,base,water,lava,beaches,range,scale) {
            const map=new SumHeightMap(new ConstantHeightMap(base),new NoiseHeightMap(Math.fround(range),scale,1,0n));
            return new HeightMapTileFactory(seed,map,min,max,lava,
                SimpleTheme.createDefault(terrain,min,max,water,true,beaches));
        }
    }
    const factories=new WeakMap();
    function factory(d,invoke) {
        if (!factories.has(d)) {
            const info=invoke("factoryInfo");
            factories.set(d,info && Object.assign(Object.create(HeightMapTileFactory.prototype),
                info,{seed:BigInt(info.seed),invoke,world:dimensionIds.get(d)[0]}));
        }
        return factories.get(d);
    }
    // Keep the script's factory identity. Each owning dimension has a separate
    // native stream and therefore needs its own serialisation snapshots.
    const views=new WeakMap();
    function attach(d,source) {
        views.set(d,d.getTileFactory());
        factories.set(d,source);
        // JavaScript callbacks belong to the live factory, outside the
        // serialised World2 graph. Keep them usable while editing tiles.
        if (nativeTree(source.getHeightMap())) flush(d);
    }
    function flush(d,tilesOnly=false) {
        const source=factories.get(d), view=views.get(d);
        if (tilesOnly && source?.map && !nativeTree(source.map)) return;
        if (!view) return source?.flush();
        if (view.min!==source.min || view.max!==source.max) {
            view.invoke("factoryResize",[source.min,source.max]);
            view.min=source.min;
            view.max=source.max;
        }
        if (view.seed!==source.seed) {
            view.invoke("factorySeed",String(source.seed));
            view.seed=source.seed;
        }
        view.map=source.getHeightMap();
        view.theme=source.getTheme();
        view.flush();
    }
    return {Theme,SimpleTheme,HeightTransform,factory,factories,attach,flush,
        fromConfiguration(data) { return data?.fancy ? FancyTheme.restore(data) : SimpleTheme.restore(data); },
        forImport(theme) { return theme instanceof FancyTheme ? theme.definition(theme.height) : theme.definition(); },
        register(types) {
        for (const type of [TileFactory,AbstractTileFactory,HeightMapTileFactory,TileFactoryFactory])
            types.set("org.pepsoft.worldpainter."+type.name,type);
        types.set("org.pepsoft.worldpainter.themes.impl.fancy.FancyTheme",FancyTheme);
        types.set("org.pepsoft.worldpainter.themes.impl.fancy.FancyPostGenerationTheme",FancyPostGenerationTheme);
        types.set("java.util.TreeMap",TreeMap);
        types.set("org.pepsoft.worldpainter.themes.Theme",Theme);
        types.set("org.pepsoft.worldpainter.themes.SimpleTheme",SimpleTheme);
    }};
};
