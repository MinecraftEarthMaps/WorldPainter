// SPDX-License-Identifier: GPL-3.0-or-later
// AbstractWorldExporter overlays detail and scaled master dimensions with
// this same read-only view. The first dimension supplies global settings.
globalThis.__flatteningBindings=function({types,call,Tile,Point,HashSet,HashMap,ArrayList,dimensionIds,
        coordinates,readOnlySnapshot:unsupported,terrainSet,builtins}) {
    const prefix="org.pepsoft.worldpainter.";
    const RODelegatingDimension=types.get(prefix+"RODelegatingDimension");
    const flood=builtins.get("FloodWithLava");
    const interior=(x,y,r)=>Math.min(x&127,y&127,127-(x&127),127-(y&127))>=r;
    function slope(get,x,y) {
        const diff=(a,b)=>Math.abs(Math.fround(get(x+a,y+b)-get(x-a,y-b)));
        return Math.fround(Math.max(Math.max(diff(1,0),diff(0,1))/2,
            Math.max(diff(1,1),diff(-1,1))/Math.fround(Math.sqrt(8))));
    }
    function count(view,x,y,r,lava,layer) {
        let n=0;
        for (let i=x-r;i<=x+r;i++) for (let j=y-r;j<=y+r;j++) {
            if (layer ? view.getBitLayerValueAt(layer,i,j) :
                view.getWaterLevelAt(i,j)>view.getIntHeightAt(i,j) && view.getBitLayerValueAt(flood,i,j)===!!lava) n++;
        }
        return n;
    }
    function distance(view,layer,x,y,max) {
        const set=(i,j)=>view.getBitLayerValueAt(layer,x+i,y+j);
        if (!set(0,0)) return 0;
        let best=Math.fround(max);
        for (let i=1;i<best;i++) {
            if (!set(-i,0) || !set(i,0) || !set(0,i) || !set(0,-i)) return i;
            for (let d=1;d<=i;d++) {
                if (!set(-i,-d) || !set(d,-i) || !set(i,d) || !set(-d,i) ||
                    (d<i && (!set(-i,d) || !set(-d,-i) || !set(i,-d) || !set(d,i)))) {
                    best=Math.min(best,Math.fround(Math.sqrt(i*i+d*d)));
                    break;
                }
            }
        }
        return best;
    }
    function sortedLayers(layers) {
        const ordered=Array.from(layers).sort((a,b)=>a.compareTo(b));
        return new ArrayList(ordered.filter((l,i)=>!i || l.compareTo(ordered[i-1])!==0));
    }
    class ReadOnlyTile extends Tile {
        getSeeds() { return null; }
        constructor() {
            if (new.target===ReadOnlyTile) throw new TypeError("Abstract tile");
            return Object.create(new.target.prototype);
        }
        isEventsInhibited() { return false; }
        repair() { return true; }
        toString() { return "ReadOnlyTile[x="+this.x+",y="+this.y+"]"; }
    }
    for (const name of ["register","unregister","addListener","removeListener","inhibitEvents","releaseEvents",
        "savePointArmed","savePointCreated","undoPerformed","redoPerformed","bufferChanged"]) ReadOnlyTile.prototype[name]=()=>{};
    for (const name of ["setHeight","setRawHeight","setTerrain","setWaterLevel","setLayerValue","setBitLayerValue",
        "clearLayerData","plantSeed","removeSeed","setMinMaxHeight","transform"]) ReadOnlyTile.prototype[name]=unsupported;

    class FlatteningTile extends ReadOnlyTile {
        constructor(view,x,y) {
            super();
            this.d=view;
            this.x=x;
            this.y=y;
            const tiles=view.dimensions.map(dim=>dim.getTile(x,y)).filter(Boolean);
            this.layers=sortedLayers(tiles.flatMap(tile=>Array.from(tile.getLayers())));
            if (!tiles.length) throw new Error("Missing flattening tile");
            // Keep the selected Tile objects live even after they are detached.
            // Nested views already own a per-chunk table, so resolve those first.
            const chosen=tiles.some(t=>t instanceof FlatteningTile)
                ? this.nestedOwners(tiles)
                : call("flatteningTile",[x,y],tiles.map(t=>dimensionIds.get(t.d))).map(i=>tiles[i]);
            this.tiles=Array.from(new Set(chosen));
            this.owners=chosen.map(t=>this.tiles.indexOf(t));
        }
        nestedOwners(tiles) {
            return Array.from({length:64},(_,i)=>{
                const x=(i>>3)<<4,y=(i&7)<<4;
                let owner;
                for (const tile of tiles.slice(0,-1)) {
                    if (tile.getBitLayerValue(builtins.get("ReadOnly"),x,y)) {owner=tile;break;}
                    if (!owner && !tile.getBitLayerValue(builtins.get("NotPresent"),x,y)) owner=tile;
                }
                owner??=tiles[tiles.length-1];
                return owner instanceof FlatteningTile ? owner.at(x,y) : owner;
            });
        }
        scalingSources() {
            const chunks=this.tiles.map(()=>[]);
            this.owners.forEach((owner,i)=>chunks[owner].push(i));
            return this.tiles.map((tile,i)=>{
                const [wi,route]=dimensionIds.get(tile.d);
                return [this.x,this.y,wi,{...route,chunks:chunks[i]}];
            });
        }
        getClass() { return FlatteningTile; }
        getMinHeight() { return this.d.min; }
        getMaxHeight() { return this.d.max; }
        at(x,y) {
            if (x<0 || x>=128 || y<0 || y>=128) throw new RangeError("Invalid tile coordinates");
            return this.tiles[this.owners[(x>>4)*8+(y>>4)]];
        }
        summary() { return call("flatteningTile",[this.x,this.y],this.tiles.map(t=>dimensionIds.get(t.d)),this.owners); }
        getAllTerrains() { return terrainSet(this.summary().terrains); }
        getHighestWaterLevel() { return this.summary().water; }
        getLayers(extra) { return extra==null ? this.layers : sortedLayers([...extra,...this.layers]); }
        hasLayer(layer) { return this.layers.some(l=>l.equals(layer)); }
        getActiveLayers() { unsupported(); }
        getLayerValue(layer,x,y) { return this.at(x,y).getLayerValue(layer,x,y); }
        getBitLayerValue(layer,x,y) { return this.at(x,y).getBitLayerValue(layer,x,y); }
        getIntHeight(x,y) { return Math.round(this.getHeight(x,y))|0; }
        getSlope(x,y) { return slope((a,b)=>this.getHeight(a,b),x,y); }
        // As in WPCore, these three methods use the enclosing dimension's
        // coordinate system with the arguments supplied by Dimension.
        getFloodedCount(x,y,r,lava) { return count(this.d,x,y,r,lava); }
        getBitLayerCount(layer,x,y,r) { return count(this.d,x,y,r,false,layer); }
        getDistanceToEdge(layer,x,y,max) { return distance(this.d,layer,x,y,max); }
        getRawHeightRange() {
            const [lo,hi]=this.summary().raw, ceiling=(this.d.max-1-this.d.min)*256;
            return lo<=0 && hi>=ceiling ? [0,ceiling] : [lo,hi];
        }
        getHeightRange() { return this.getRawHeightRange().map(n=>Math.fround(this.d.min+Math.fround(n)/256)); }
        getIntHeightRange() { return this.getHeightRange().map(n=>Math.round(n)|0); }
    }
    for (const method of ["getHeight","getRawHeight","getTerrain","getWaterLevel","getLayersAt"])
        FlatteningTile.prototype[method]=function(x,y) { return this.at(x,y)[method](x,y); };

    class FlatteningDimension extends RODelegatingDimension {
        constructor(...args) {
            const dims=args.flat();
            if (!dims.length) throw new TypeError("Expected at least one dimension");
            super(dims[0]);
            this.dimensions=dims;
            this.scale=1;
            this.min=dims[0].getMinHeight();
            this.max=dims[0].getMaxHeight();
            this.cache=new HashMap();
            const coords=new HashSet();
            this.extent=dims[0].getExtent();
            this.minX=this.minY=2147483647;
            this.maxX=this.maxY=-2147483648;
            for (const d of dims) {
                coords.addAll(d.getTileCoords());
                this.minX=Math.min(this.minX,d.getLowestX());
                this.maxX=Math.max(this.maxX,d.getHighestX());
                this.minY=Math.min(this.minY,d.getLowestY());
                this.maxY=Math.max(this.maxY,d.getHighestY());
                const r=d.getExtent();
                this.extent=r && this.extent ? this.extent.union(r) : null;
            }
            const points=Array.from(coords,p=>[p.x,p.y]);
            this.coords=new HashSet(call("scaleOrder",points,false).map(([x,y])=>new Point(x,y)));
        }
        getClass() { return FlatteningDimension; }
        getScale() { return this.scale; }
        setScale(scale) { this.scale=Math.fround(scale); }
        getExtent() { return this.extent; }
        getTileCoords() { return this.coords; }
        getTileCount() { return this.coords.size(); }
        getLowestX() { return this.minX; }
        getLowestY() { return this.minY; }
        getHighestX() { return this.maxX; }
        getHighestY() { return this.maxY; }
        getWidth() { return (this.maxX-this.minX+1)|0; }
        getHeight() { return (this.maxY-this.minY+1)|0; }
        getTile(x,y) {
            const p=new Point(...coordinates(x,y));
            if (this.cache.has(p)) return this.cache.get(p);
            if (!this.coords.contains(p)) return null;
            const tile=new FlatteningTile(this,p.x,p.y);
            this.cache.put(p,tile);
            return tile;
        }
        getIntHeightAt(x,y,missing=-2147483648) {
            [x,y]=coordinates(x,y);
            return this.getTile(x>>7,y>>7)?.getIntHeight(x&127,y&127) ?? missing;
        }
        getLayerValueAt(l,x,y) {
            [x,y]=coordinates(x,y);
            return this.getTile(x>>7,y>>7)?.getLayerValue(l,x&127,y&127) ?? l.getDefaultValue();
        }
        getBitLayerValueAt(l,x,y) {
            [x,y]=coordinates(x,y);
            return this.getTile(x>>7,y>>7)?.getBitLayerValue(l,x&127,y&127) ?? false;
        }
        getSlope(x,y) {
            if (interior(x,y,1)) return this.getTile(x>>7,y>>7)?.getSlope(x&127,y&127) ?? 0;
            return slope((a,b)=>this.getHeightAt(a,b),x,y);
        }
        getFloodedCount(x,y,r,lava) {
            if (interior(x,y,r)) return this.getTile(x>>7,y>>7)?.getFloodedCount(x&127,y&127,r,lava) ?? 0;
            return count(this,x,y,r,lava);
        }
        getDistanceToEdge(l,x,y,max) {
            if (interior(x,y,Math.ceil(max))) return this.getTile(x>>7,y>>7)?.getDistanceToEdge(l,x&127,y&127,max) ?? 0;
            return distance(this,l,x,y,max);
        }
        union(key,method,...args) {
            if (!this[key]) {
                const result=new HashSet();
                for (const d of this.dimensions) result.addAll(d[method](...args));
                this[key]=result;
            }
            return this[key];
        }
        getAllTerrains() { return this.union("terrains","getAllTerrains"); }
        getAllLayers(combined=false) { return this.union(combined?"combined":"layers","getAllLayers",!!combined); }
        containsOneOf(...layers) { return layers.flat().some(l=>this.getAllLayers(false).contains(l)); }
        isBorderTile(x,y) {
            let result=false;
            for (const d of this.dimensions) {
                if (d.isTilePresent(x,y)) return false;
                if (d.isBorderTile(x,y)) result=true;
            }
            return result;
        }
        visitTilesForEditing() { unsupported(); }
    }
    for (const method of ["getHeight","getRawHeight","getWaterLevel"])
        FlatteningDimension.prototype[method+"At"]=function(x,y) {
            [x,y]=coordinates(x,y);
            const missing=method==="getHeight" ? Math.fround(2**-149) : -2147483648;
            return this.getTile(x>>7,y>>7)?.[method](x&127,y&127) ?? missing;
        };
    for (const [path,type] of [["ReadOnlyTile",ReadOnlyTile],["exporting.FlatteningDimension",FlatteningDimension],
            ["exporting.FlatteningDimension$FlatteningTile",FlatteningTile]]) {
        Object.assign(type,{getName:()=>prefix+path,getSimpleName:()=>type.name,isInstance:v=>v instanceof type});
        types.set(prefix+path,type);
    }
};
