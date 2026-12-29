// SPDX-License-Identifier: GPL-3.0-or-later
// Direct Java.type callers can supply their own factory and a finite graph
// of height maps. The common wp.createWorld() bitmap path stays batched.
globalThis.__heightImporter = function({call,types,heightMaps,themes,Configuration,World2,
    Dimension,Anchor,Role,HistoryEntry,Terrain,Point,FrostSettings,builtins,dimensionIds,events,undo}) {
    const {BitmapHeightMap,TransformingHeightMap,nativeTree}=heightMaps;
    const importReader=__importHeightReader;
    delete globalThis.__importHeightReader;
    const HeightMapTileFactory=types.get("org.pepsoft.worldpainter.HeightMapTileFactory");
    const defaults={
        worldLowLevel:0,worldHighLevel:255,worldWaterLevel:62,minHeight:0,maxHeight:256,
        imageLowLevel:0,imageHighLevel:255,voidBelowLevel:0,voidBelow:false,onlyRaise:false,
        minecraftSeed:27594263n,name:null,imageFile:null,theme:null,platform:null
    };
    class HeightMapImporter {
        constructor() {
            Object.assign(this,defaults,{tileFactory:null,heightMap:null,
                platform:Configuration.getInstance().getDefaultPlatform()});
        }
        getClass() { return HeightMapImporter; }
        getHeightMap() { return this.heightMap; }
        setHeightMap(map) {
            if (map!=null && !map.getExtent()) throw new RangeError("Height map must have an extent");
            this.heightMap=map;
        }
        getTileFactory() { return this.tileFactory; }
        setTileFactory(factory) {
            this.tileFactory=factory;
            if (factory instanceof HeightMapTileFactory && !this.theme) this.setTheme(factory.getTheme());
        }
        importToNewWorld(anchor,progress=null) {
            const r=this.heightMap.getExtent(), factory=this.tileFactory;
            const world=new World2(this.platform,this.minecraftSeed,factory);
            world.addHistoryEntry(HistoryEntry.WORLD_IMPORTED_FROM_HEIGHT_MAP,this.imageFile);
            world.setName(this.name);
            let d;
            if (anchor.equals(Anchor.NORMAL_DETAIL)) {
                d=world.getDimension(anchor);
            } else {
                const map=factory.getHeightMap(), master=anchor.role===Role.MASTER;
                const copy=new HeightMapTileFactory(factory.getSeed(),master?map.scaled(1/16):map,
                    factory.getMinHeight(),factory.getMaxHeight(),factory.isFloodWithLava(),factory.getTheme());
                d=new Dimension(world,anchor.getDefaultName(),this.minecraftSeed,copy,anchor);
                if (master) d.setScale(16);
                world.addDimension(d);
            }
            const config=Configuration.getInstance();
            world.setCreateGoodiesChest(config.isDefaultCreateGoodiesChest());
            world.setMapFeatures(config.isDefaultMapFeatures());
            world.setGameType(config.getDefaultGameType());
            world.setAllowCheats(config.isDefaultAllowCheats());
            if (!(this.imageHighLevel>=this.maxHeight && this.worldHighLevel<this.maxHeight)) {
                const frost=new FrostSettings();
                frost.setMode(FrostSettings.MODE_FLAT);
                d.setLayerSettings(builtins.get("Frost"),frost);
            }
            this.importToDimension(d,true,progress);
            d.setGenerator(config.getDefaultGenerator());
            const settings=config.getDefaultTerrainAndLayerSettings();
            for (const key of ["Border","BorderSize","WallType","RoofType","SubsurfaceMaterial",
                "TopLayerMinDepth","TopLayerVariation"]) d["set"+key](settings["get"+key]());
            d.setBorderLevel(this.worldWaterLevel);
            d.setPopulate(settings.isPopulate());
            d.setBottomless(settings.isBottomless());
            for (const [layer,value] of settings.getAllLayerSettings())
                d.setLayerSettings(layer,value.clone());
            d.getLayerSettings(builtins.get("Resources")).setMinimumLevel(config.getDefaultResourcesMinimumLevel());
            d.setGridEnabled(config.isDefaultGridEnabled());
            d.setGridSize(config.getDefaultGridSize());
            d.setContoursEnabled(config.isDefaultContoursEnabled());
            d.setContourSeparation(config.getDefaultContourSeparation());
            world.setSpawnPoint(new Point(r.x+(r.width>>1),r.y+(r.height>>1)));
            d.setLastViewPosition(world.getSpawnPoint());
            return world;
        }
        importToDimension(d,createTiles,progress=null) {
            for (const key of ["minHeight","maxHeight"]) {
                const value=key==="minHeight" ? d.getMinHeight() : d.getMaxHeight();
                if (value!==this[key])
                    throw new RangeError("Dimension has different "+key+" ("+value+") than configured ("+this[key]+")");
            }
            d.getWorld()?.addHistoryEntry(HistoryEntry.WORLD_HEIGHT_MAP_IMPORTED_TO_DIMENSION,d.getName(),this.imageFile);
            const map=this.heightMap, r=map.getExtent();
            const x0=r.x>>7, y0=r.y>>7, x1=(r.x+r.width-1)>>7, y1=(r.y+r.height-1)>>7;
            const count=(x1-x0+1)*(y1-y0+1);
            const scaled=!(map instanceof BitmapHeightMap || (map instanceof TransformingHeightMap &&
                map.getScaleX()===1 && map.getScaleY()===1 && map.getBaseHeightMap() instanceof BitmapHeightMap));
            const seed=String(d.getSeed());
            const scripted=!nativeTree(map);
            const reader=scripted && importReader([this.minHeight,this.maxHeight],
                [this.imageLowLevel,this.imageHighLevel],[this.worldLowLevel,this.worldHighLevel],
                this.worldWaterLevel,scaled,seed);
            let done=0;
            for (let tx=x0;tx<=x1;tx++) for (let ty=y0;ty<=y1;ty++) {
                let tile=d.getTileForEditing(tx,ty);
                const fresh=tile==null;
                if (fresh && createTiles) tile=this.tileFactory.createTile(tx,ty);
                if (tile) {
                    if (!fresh) tile.inhibitEvents();
                    try {
                        const [wi,id]=dimensionIds.get(tile.d);
                        let target=null;
                        if (!scripted && fresh && id.detached!=null && !events.observed(tile) && !undo.tracked(tile.d) &&
                            (!this.theme || this.theme.apply===themes.SimpleTheme.prototype.apply)) {
                            target=[wi,id.detached,this.theme?.compiledId(wi) ?? null];
                        }
                        const columns=!scripted && call("importHeightTile",{map:map.nativeId(),position:[tx,ty],seed,target,
                            limits:[this.minHeight,this.maxHeight],image:[this.imageLowLevel,this.imageHighLevel],
                            levels:[this.worldLowLevel,this.worldHighLevel],water:this.worldWaterLevel,scaled,
                            void:this.voidBelow?this.voidBelowLevel:null});
                        if (scripted || columns) {
                            const heights=columns && columns[0], mask=columns && new Set(columns[1]);
                            for (let u=0;u<128;u++) for (let v=0;v<128;v++) {
                                const i=u*128+v, x=(tx<<7)+u, y=(ty<<7)+v, inside=r.contains(x,y);
                                if (!fresh && !inside) continue;
                                // The next callback can inspect the edits made by this one.
                                const level=scripted && inside ? Number(this.heightMap["getHeight(int,int)"](x,y)) : null;
                                const z=scripted ? reader(x,y,level) : Math.fround(heights[i]);
                                if (!fresh && this.onlyRaise) {
                                    if (!(z>tile.getHeight(u,v))) continue;
                                    tile.setHeight(u,v,z);
                                } else {
                                    tile.setHeight(u,v,z);
                                    if (!inside) tile.setTerrain(u,v,Terrain.BEACHES);
                                    tile.setWaterLevel(u,v,this.worldWaterLevel);
                                    const makeVoid=scripted ? this.voidBelow && (!inside || level<=this.voidBelowLevel) : mask.has(i);
                                    if (makeVoid) tile.setBitLayerValue(builtins.get("Void"),u,v,true);
                                }
                                if (inside) this.theme?.apply(tile,u,v);
                            }
                        }
                    } finally {
                        if (!fresh) tile.releaseEvents();
                    }
                    if (fresh) d.addTile(tile);
                }
                done++;
                progress?.setProgress(Math.fround(Math.fround(done)/Math.fround(count)));
            }
        }
    }
    for (const [key,value] of Object.entries(defaults)) {
        const suffix=key[0].toUpperCase()+key.slice(1);
        HeightMapImporter.prototype[(typeof value==="boolean"?"is":"get")+suffix]=function(){return this[key];};
        HeightMapImporter.prototype["set"+suffix]=function(v) {
            if (typeof value==="number") this[key]=key.startsWith("image") || key==="voidBelowLevel"?Number(v):v|0;
            else if (typeof value==="bigint") this[key]=BigInt.asIntN(64,BigInt(v));
            else if (typeof value==="boolean") this[key]=!!v;
            else this[key]=v;
        };
    }
    types.set("org.pepsoft.worldpainter.importing.HeightMapImporter",HeightMapImporter);
};
