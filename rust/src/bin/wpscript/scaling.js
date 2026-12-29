// SPDX-License-Identifier: GPL-3.0-or-later
// ScalingHelper captures its coverage and layer keys at construction, but
// later samples read the current contents of the supplied map.
globalThis.__scalingBindings=function({types,call,Dimension,Tile,Point,HashSet,HashMap,dimensionIds,detach,coordinates,readOnlySnapshot,bindViewRanges,TileVisitationBuilder,Rectangle}) {
    const prefix="org.pepsoft.worldpainter.";
    const Factory=types.get(prefix+"HeightMapTileFactory");
    const round=x=>Math.max(-2147483648,Math.min(2147483647,Math.round(Math.fround(x))))|0;
    class ScalingHelper {
        constructor(tiles,factory,scale) {
            this.scale=Math.fround(scale);
            if (!Number.isFinite(this.scale) || this.scale<=0) throw new RangeError("Expected positive scale");
            if (!(factory instanceof Factory)) throw new TypeError("Expected HeightMapTileFactory");
            this.source=tiles;
            this.factory=factory;
            this.mapped=factory.getHeightMap().scaled(this.scale);
            this.mapped.setSeed(factory.getSeed());
            factory.getTheme().setSeed(factory.getSeed());
            this.coords=new HashSet();
            this.layers=new HashSet();
            this.minX=this.minY=2147483647;
            this.maxX=this.maxY=-2147483648;
            const scaled=n=>round(Math.fround(n)*this.scale)>>7;
            for (const t of tiles.values()) {
                if (!(t instanceof Tile)) throw new TypeError("Expected a map of tiles");
                this.owner ??= dimensionIds.get(t.d)?.[0] ?? t.scalingSources?.()[0][2];
                this.layers.addAll(t.getLayers());
                const x0=scaled(t.x<<7),x1=scaled((t.x<<7)|127);
                const y0=scaled(t.y<<7),y1=scaled((t.y<<7)|127);
                this.minX=Math.min(this.minX,x0);
                this.minY=Math.min(this.minY,y0);
                this.maxX=Math.max(this.maxX,x1);
                this.maxY=Math.max(this.maxY,y1);
                for (let x=x0;x<=x1;x++) for (let y=y0;y<=y1;y++) this.coords.add(new Point(x,y));
            }
            const ordered=call("scaleOrder",Array.from(this.coords,p=>[p.x,p.y]),false);
            this.coords=new HashSet(ordered.map(([x,y])=>new Point(x,y)));
            this.owner ??= factory.world ?? call("tileRegistry");
        }
        getClass() { return ScalingHelper; }
        getTileCoords() { return this.coords; }
        getLowestTileX() { return this.minX; }
        getHighestTileX() { return this.maxX; }
        getLowestTileY() { return this.minY; }
        getHighestTileY() { return this.maxY; }
        looseTiles(x,y,create) {
            const {source,scale}=this;
            const tiles=[];
            // The interpolation apron uses a float reciprocal. Discrete
            // positions use division, which can round to a different tile.
            const inv=Math.fround(1/scale);
            function edge(n,upper) {
                const v=Math.fround(create ? ((n<<7)|(upper?127:0)) : n);
                const a=Math.fround(v*inv), b=Math.fround(v/scale);
                return Math.floor((upper ? Math.max(a,b)+3 : Math.min(a,b)-3)/128);
            }
            const x0=edge(x,false),x1=edge(x,true),y0=edge(y,false),y1=edge(y,true);
            function include(t) {
                if (!t) return;
                if (t.scalingSources) tiles.push(...t.scalingSources());
                else tiles.push([t.x,t.y,...dimensionIds.get(t.d)]);
            }
            if ((x1-x0+1)*(y1-y0+1)<=4096 && source instanceof HashMap &&
                x0>=-131072 && y0>=-131072 && x1<131072 && y1<131072) {
                for (let a=x0;a<=x1;a++) for (let b=y0;b<=y1;b++) include(source.get(new Point(a,b)));
            } else {
                for (const t of source.values()) include(t);
            }
            return tiles;
        }
        request(x,y,create,layer) {
            const {factory,scale,owner}=this;
            const theme=factory.getTheme();
            // A ScaledDimension borrows the live native grid directly.
            const dimension=this.dimension && dimensionIds.get(this.dimension)?.[1];
            const tiles=dimension ? [] : this.looseTiles(x,y,create);
            const layers=create ? Array.from(this.layers,l=>[l.index,!!l.discrete]) :
                (layer ? [[layer.index,false]] : []);
            return call("scaleTile",{owner,dimension,tiles,layers,scale,limits:[factory.getMinHeight(),factory.getMaxHeight()],
                original:factory.getHeightMap().nativeId(),mapped:this.mapped.nativeId(),theme:theme.compiledId(owner),
                water:theme.getWaterHeight(),lava:factory.isFloodWithLava(),position:[x|0,y|0],create,layer:layer?.index});
        }
        getHeightAt(x,y) { return this.request(x,y,false); }
        getLayerValueAt(layer,x,y) {
            if (layer.discrete || !this.layers.contains(layer)) return layer.getDefaultValue();
            return Math.round(this.request(x,y,false,layer));
        }
        getBitLayerValueAt(layer,x,y) { return this.getLayerValueAt(layer,x,y)>=1; }
        createScaledTile(x,y) {
            if (!this.coords.contains(new Point(x,y))) return null;
            const [slot,tx,ty]=this.request(x,y,true);
            return detach(Object.assign(Object.create(Tile.prototype),{x:tx,y:ty}),this.owner,slot);
        }
        getAllScaledTiles(progress) {
            const result=new HashSet();
            for (const p of this.coords) {
                result.add(this.createScaledTile(p.x,p.y));
                progress?.setProgress(Math.fround(result.size()/this.coords.size()));
            }
            return result;
        }
    }
    class RODelegatingDimension extends Dimension {
        getGarden() { return this.source.getGarden(); }
        constructor(source) {
            if (new.target===RODelegatingDimension) throw new TypeError("Abstract dimension");
            const view=Object.create(new.target.prototype);
            view.source=source;
            for (const key of Object.keys(source)) {
                if (typeof source[key]!=="function" || key in view) continue;
                if (/^(get|is|has|contains)/.test(key)) view[key]=(...args)=>source[key](...args);
                else view[key]=readOnlySnapshot;
            }
            for (const key of ["registerUndoManager","unregisterUndoManager","addDimensionListener",
                "addPropertyChangeListener","removeDimensionListener","removePropertyChangeListener","armSavePoint"])
                view[key]=()=>{};
            bindViewRanges(view);
            return view;
        }
        isUndoAvailable() { return false; }
        isEventsInhibited() { return false; }
        getTileForEditing() { return null; }
        visitTiles() { return this.visitation(true); }
        visitTilesForEditing() { return this.visitation(false); }
        visitation(readOnly) {
            // TileVisitationBuilder uses the empty superclass tiles.size()
            // for progress but the virtual getTileCoords() for traversal.
            return new TileVisitationBuilder(this,readOnly,()=>({
                coords:call("scaleOrder",Array.from(this.getTileCoords(),p=>[p.x,p.y]),true),
                get:(x,y)=>readOnly ? this.getTile(x,y) : this.getTileForEditing(x,y),
                total:0
            }));
        }
        getExtent() { return new Rectangle(2147483647,2147483647,2,2); }
        getLayersAt(x,y) {
            [x,y]=coordinates(x,y);
            return this.getTile(x>>7,y>>7)?.getLayersAt(x&127,y&127) ?? null;
        }
        getBitLayerCount(layer,x,y,r) {
            if (((x-r)>>7)===((x+r)>>7) && ((y-r)>>7)===((y+r)>>7))
                return this.getTile(x>>7,y>>7)?.getBitLayerCount(layer,x&127,y&127,r) ?? 0;
            let count=0;
            for (let i=-r;i<=r;i++) for (let j=-r;j<=r;j++)
                if (this.getBitLayerValueAt(layer,x+i,y+j)) count++;
            return count;
        }
        isTilePresent(x,y) { return this.getTile(x,y)!=null; }
        getTile(x,y) {
            const p=new Point(...coordinates(x,y));
            const tile=this.cache.get(p) ?? this.helper.createScaledTile(p.x,p.y);
            if (tile) this.cache.put(p,tile);
            return tile;
        }
        getTiles() {
            // RODelegatingDimension enumerates the original collection and
            // substitutes any tiles already cached under the same coordinates.
            if (!this.all) {
                this.all=new HashSet();
                for (const t of this.source.getTiles()) this.all.add(this.cache.get(new Point(t.x,t.y)) ?? t);
            }
            return this.all;
        }
        // Dimension.getAutoBiome uses the virtual tile lookup, not the
        // delegate's unscaled coordinates. Resolve the owning chunk on overlays.
        getAutoBiome(x,y,missing=-1,defaultBiome=-1) {
            const tileArg=x instanceof Tile;
            const dim=this.getAnchor().dim;
            if (dim===1 || dim===2) return dim===1 ? 8 : 9;
            let tile=tileArg ? x : this.getTile(x>>7,y>>7);
            if (!tile) return missing;
            const u=tileArg ? y : x&127, v=tileArg ? missing : y&127;
            if (typeof tile.at==="function") tile=tile.at(u,v);
            return tile.d.getAutoBiome(tile,u,v,tileArg ? defaultBiome : missing);
        }
        getTerrainAt(x,y) {
            [x,y]=coordinates(x,y);
            return this.getTile(x>>7,y>>7)?.getTerrain(x&127,y&127) ?? null;
        }
    }
    class ScaledDimension extends RODelegatingDimension {
        constructor(source,scale) {
            super(source);
            this.cache=new HashMap();
            const tiles=new HashMap();
            // ScaledDimension passes the protected Dimension.tiles map
            // directly. Delegating views have no backing entries of their own.
            if (!(source instanceof RODelegatingDimension)) {
                tiles.values=()=>source.getTiles();
                tiles.get=p=>source.getTile(p.x,p.y);
            }
            this.helper=new ScalingHelper(tiles,source.getTileFactory(),scale);
            if (dimensionIds.has(source)) {
                this.helper.dimension=source;
                this.helper.owner=dimensionIds.get(source)[0];
            }
            this.scale=Math.fround(source.getScale()/this.helper.scale);
        }
        getClass() { return ScaledDimension; }
        getScale() { return this.scale; }
        setScale(scale) { this.scale=Math.fround(scale); }
        getTileCoords() { return this.helper.getTileCoords(); }
        getTileCount() { return this.getTileCoords().size(); }
        getLowestX() { return this.helper.getLowestTileX(); }
        getLowestY() { return this.helper.getLowestTileY(); }
        getHighestX() { return this.helper.getHighestTileX(); }
        getHighestY() { return this.helper.getHighestTileY(); }
        getWidth() { return (this.getHighestX()-this.getLowestX()+1)|0; }
        getHeight() { return (this.getHighestY()-this.getLowestY()+1)|0; }
        getHeightAt(x,y) { return this.helper.getHeightAt(...coordinates(x,y)); }
        getIntHeightAt(x,y) { return round(this.getHeightAt(x,y)); }
        nearest(x,y) { return coordinates(x,y).map(n=>round(Math.fround(n)/this.helper.scale)); }
        getWaterLevelAt(x,y) { return this.source.getWaterLevelAt(...this.nearest(x,y)); }
        getLayerValueAt(layer,x,y) {
            return layer.discrete ? this.source.getLayerValueAt(layer,...this.nearest(x,y))
                : this.helper.getLayerValueAt(layer,...coordinates(x,y));
        }
        getBitLayerValueAt(layer,x,y) {
            return layer.discrete ? this.source.getBitLayerValueAt(layer,...this.nearest(x,y))
                : this.helper.getBitLayerValueAt(layer,...coordinates(x,y));
        }
    }
    for (const name of ["getRawHeightAt","getDistanceToEdge","getFloodedCount","getSlope","isBorderTile"])
        ScaledDimension.prototype[name]=readOnlySnapshot;
    for (const type of [ScalingHelper,RODelegatingDimension,ScaledDimension]) {
        Object.assign(type,{getName:()=>prefix+type.name,getSimpleName:()=>type.name,isInstance:v=>v instanceof type});
        types.set(prefix+type.name,type);
    }
};
