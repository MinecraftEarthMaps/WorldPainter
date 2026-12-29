// SPDX-License-Identifier: GPL-3.0-or-later
// Keep Java collections and layer identities live in script space. Rust
// constructs the actual tile factory theme and evaluates its layer caches.
globalThis.__themes=function(call,Terrain,HashMap,ArrayList,wrapLayer,dimensionIds,local,{HeightTransform,HeightFilter,ThemeFilter}) {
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
        apply(tile,x,y) {
            const [world,anchor]=dimensionIds.get(tile.d);
            if (!this.compiled.has(world)) this.compiled.set(world,__lease(call("compileTheme",world,this.definition()),5));
            call("applyCompiledTheme",world,anchor,this.compiled.get(world)(),tile.x*128+local(x),tile.y*128+local(y));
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
    return {SimpleTheme,HeightTransform,register(types) {
        types.set("java.util.TreeMap",TreeMap);
        types.set("org.pepsoft.worldpainter.themes.Theme",Theme);
        types.set("org.pepsoft.worldpainter.themes.SimpleTheme",SimpleTheme);
    }};
};
