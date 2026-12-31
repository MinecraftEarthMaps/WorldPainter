// SPDX-License-Identifier: GPL-3.0-or-later
// WPCore layers.tunnel. Lists and NoiseSettings remain live until the
// destination world consumes the layer, just as for CombinedLayer members.
globalThis.__tunnelBindings=function({call,enumType,ScalarLayer,CustomLayer,CombinedLayer,UndergroundPocketsLayer,
    wrapLayer,mixedMaterial,NoiseSettings,ArrayList,Anchor,Role,Capability,heightMaps,dimensionIds,builtins,types,undo}) {
    const Mode=enumType(["FIXED_HEIGHT","CONSTANT_DEPTH","INVERTED_DEPTH","CUSTOM_DIMENSION","FIXED_HEIGHT_ABOVE_FLOOR"]);
    const LayerMode=enumType(["CAVE","FLOATING"]);
    const FillMode=enumType(["CAVE_AIR","AIR","LIGHT","MIXED_MATERIAL"]);
    const EdgeShape=enumType(["SHEER","LINEAR","SMOOTH","ROUNDED"]);
    const pending=new Set();
    const modes={mode:LayerMode,floorMode:Mode,roofMode:Mode,fillMode:FillMode,bottomEdgeShape:EdgeShape};
    const lists=["orderedFloorLayers","orderedRoofLayers"];
    const materials=["floorMaterial","wallMaterial","roofMaterial","fillMaterial"];
    const noise=["floorNoise","roofNoise","wallNoise"];
    const ints=["floorLevel","roofLevel","floorMin","floorMax","roofMin","roofMax","floorWallDepth","roofWallDepth",
        "floodLevel","fillLightLevel","biomeHeightAboveGround"];
    const flags=["stalactites","stalagmites","floodWithLava","removeWater","applyBiomesAboveGround","applyBiomesBelowGround"];
    class LayerSettings {
        constructor(min,max) {
            Object.assign(this,{minLevel:min|0,maxLevel:max|0,layer:null,intensity:50,variation:null,invert:false});
        }
        getLayer() { return this.layer; }
        setLayer(l) { this.layer=l; }
        getIntensity() { return this.intensity; }
        setIntensity(v) { this.intensity=v|0; }
        getVariation() { return this.variation; }
        setVariation(v) { this.variation=v; }
        getMinLevel() { return this.minLevel; }
        setMinLevel(v) { this.minLevel=v|0; }
        getMaxLevel() { return this.maxLevel; }
        setMaxLevel(v) { this.maxLevel=v|0; }
        isInvert() { return this.invert; }
        setInvert(v) { this.invert=!!v; }
        clone() {
            const c=Object.assign(Object.create(LayerSettings.prototype),this);
            if (c.layer instanceof CustomLayer) c.layer=c.layer.clone();
            if (c.variation) c.variation=c.variation.clone();
            return c;
        }
    }
    class TunnelLayer extends ScalarLayer {
        constructor(name,mode,paint,platform) {
            if (!mode) throw new TypeError("mode");
            super(name,name,paint);
            this.tunnel={mode,floorMode:Mode.FIXED_HEIGHT,roofMode:Mode.FIXED_HEIGHT_ABOVE_FLOOR,
                fillMode:platform.capabilities.contains(Capability.NAME_BASED)?FillMode.CAVE_AIR:FillMode.AIR,
                bottomEdgeShape:EdgeShape.SMOOTH,floorLevel:32,roofLevel:16,floorWallDepth:4,roofWallDepth:4,
                floorMin:-2147483648,roofMin:-2147483648,floorMax:2147483647,roofMax:2147483647,
                floodLevel:-2147483648,fillLightLevel:8,biomeHeightAboveGround:16,tunnelBiome:null,floorDimensionId:null};
            for (const key of flags) this.tunnel[key]=false;
            for (const key of [...lists,...materials,...noise]) this.tunnel[key]=null;
            pending.add(this);
        }
        read() {
            if (this.tunnel) return this.tunnel;
            const data=call("combinedMembers",this.index);
            for (const [k,type] of Object.entries(modes)) if (data[k]!=null) data[k]=type.valueOf(data[k]);
            for (const k of noise) data[k]=NoiseSettings.from(data[k]);
            for (const k of materials) data[k]=mixedMaterial(data[k]);
            for (const k of lists) if (data[k]) data[k]=ArrayList.from(data[k],row=>
                Object.assign(Object.create(LayerSettings.prototype),row,{layer:wrapLayer(row.layer),variation:NoiseSettings.from(row.variation)}));
            pending.add(this);
            return this.tunnel=data;
        }
        definition() {
            const data={...this.tunnel}, ids=[];
            for (const key of lists) if (data[key]) data[key]=Array.from(data[key],item=>{
                ids.push(item.layer.index);
                return {minLevel:item.minLevel,maxLevel:item.maxLevel,intensity:item.intensity,variation:item.variation,invert:item.invert};
            });
            return [this.index,data,ids,[],"tunnel"];
        }
        getLayerMode() { return this.read().mode; }
        getType() { return this.getLayerMode()===LayerMode.CAVE?"Cave/Tunnel":"Floating Dimension"; }
        isExportableToFile() { return this.getFloorMode()!==Mode.CUSTOM_DIMENSION; }
        isFloorDimensionShapeDirty() { return !!this.dirty; }
        setFloorDimensionShapeDirty(v) { this.dirty=!!v; }
        setMinMaxHeight(oldMin,min,oldMax,max) {
            for (const key of lists) for (const row of this.read()[key] ?? []) {
                if (row.minLevel===oldMin || row.minLevel<min) row.minLevel=min;
                if (row.maxLevel===oldMax-1 || row.maxLevel>=max) row.maxLevel=max-1;
            }
        }
        clone() {
            if (!this.isExportableToFile()) throw new Error("TunnelLayers with a floor dimension are not Cloneable");
            const copy=super.clone();
            copy.tunnel={...this.read()};
            copy.dirty=this.dirty;
            for (const key of [...noise,"floorMaterial","wallMaterial","roofMaterial"])
                if (copy.tunnel[key]) copy.tunnel[key]=copy.tunnel[key].clone();
            for (const key of lists) if (copy.tunnel[key]) copy.tunnel[key]=ArrayList.from(copy.tunnel[key],v=>v.clone());
            pending.add(copy);
            return copy;
        }
        floorDimension(d) {
            if (this.getFloorDimensionId()==null) throw new Error("Missing floor dimension ID");
            const a=d.getAnchor(),role=this.getLayerMode()===LayerMode.CAVE?Role.CAVE_FLOOR:Role.FLOATING_FLOOR;
            return d.getWorld().getDimension(new Anchor(a.dim,role,a.invert,this.getFloorDimensionId()));
        }
        updateFloorDimension(d,name) { return this.syncFloor(d,name,true); }
        updateFloorDimensionTiles(d) { this.syncFloor(d,null,false); }
        syncFloor(d,name,shape) {
            const floor=this.floorDimension(d),factory=floor.getTileFactory();
            if (name!=null) floor.setName(name);
            const old=new Map();
            if (shape) for (const p of floor.getTileCoords()) old.set(p.x+","+p.y,p);
            for (const p of d.getTileCoords()) {
                if (!d.getTile(p).hasLayer(this)) continue;
                if (!floor.isTilePresent(p.x,p.y)) {
                    floor.addTile(factory.createTile(p.x,p.y));
                    if (shape) this.dirty=true;
                }
                if (shape) {
                    undo.edit(floor);
                    const [any,changed]=call("tunnelFloorMask",dimensionIds.get(d)[0],d.getAnchor(),floor.getAnchor(),this.index,[p.x,p.y]);
                    if (changed) this.dirty=true;
                    if (any) old.delete(p.x+","+p.y);
                }
            }
            for (const p of old.values()) {
                floor.getTileForEditing(p).setBitLayerValue(builtins.get("NotPresentBlock"));
                this.dirty=true;
            }
            return floor;
        }
        getHelper(d) { return new TunnelLayerHelper(this,d); }
        static find(floor) {
            const a=floor.getAnchor();
            if (a.role!==Role.CAVE_FLOOR && a.role!==Role.FLOATING_FLOOR) throw new Error("Expected a floor dimension");
            const detail=floor.getWorld().getDimension(new Anchor(a.dim,Role.DETAIL,a.invert,0));
            const mode=a.role===Role.CAVE_FLOOR?LayerMode.CAVE:LayerMode.FLOATING;
            const layer=detail?.getCustomLayers().find(l=>l instanceof TunnelLayer && l.getLayerMode()===mode && l.getFloorDimensionId()===a.id);
            if (!layer) throw new Error("Could not find TunnelLayer for floor dimension "+a);
            return layer;
        }
        static isLayerTypeSupportedForCaveFloorDimension(type) {
            return ![TunnelLayer,UndergroundPocketsLayer,...["Caves","Caverns","Chasms","Resources","Populate","ReadOnly"]
                .map(k=>builtins.get(k).constructor)].some(t=>type===t || type.prototype instanceof t);
        }
        static isLayerSupportedForCaveFloorDimension(l) {
            return TunnelLayer.isLayerTypeSupportedForCaveFloorDimension(l.getClass()) &&
                (!(l instanceof CombinedLayer) || Array.from(l.getLayers()).every(c=>TunnelLayer.isLayerSupportedForCaveFloorDimension(c)));
        }
    }
    TunnelLayer.isLayerTypeSupportedForFloatingFloorDimension=TunnelLayer.isLayerTypeSupportedForCaveFloorDimension;
    TunnelLayer.isLayerSupportedForFloatingFloorDimension=TunnelLayer.isLayerSupportedForCaveFloorDimension;
    for (const key of [...ints,...flags,...materials,...noise,...lists,"floorDimensionId","tunnelBiome",
        "floorMode","roofMode","fillMode","bottomEdgeShape"]) {
        const field=key.replace(/^ordered/,""), suffix=field[0].toUpperCase()+field.slice(1);
        TunnelLayer.prototype[(flags.includes(key)?"is":"get")+suffix]=function(){return this.read()[key];};
        TunnelLayer.prototype["set"+suffix]=function(v){this.read()[key]=ints.includes(key)?v|0:flags.includes(key)?!!v:v;};
    }
    const clamp=(min,v,max)=>Math.min(max,Math.max(min,v));
    const round=v=>Math.floor(v+0.5)|0;
    class TunnelLayerHelper {
        constructor(layer,d) {
            this.layer=layer;
            this.floor=layer.getFloorMode()===Mode.CUSTOM_DIMENSION && layer.getFloorDimensionId()!=null && d ? layer.floorDimension(d):null;
            for (const [key,offset] of [["floor",177766561n],["roof",184818453n]]) {
                const n=layer.read()[key+"Noise"];
                if (!n) continue;
                const m=new heightMaps.NoiseHeightMap(n,offset);
                if (d) m.setSeed(d.getSeed());
                this[key+"Noise"]=(x,y)=>m.getHeight(x,y);
                this[key+"Offset"]=n.getRange();
            }
            const depth=Math.max(layer.getFloorWallDepth(),layer.getRoofWallDepth());
            this.wall=d?.getDistancesToEdge(layer,depth);
            this.edge=d && layer.getLayerMode()===LayerMode.FLOATING && layer.getRoofMode()===Mode.FIXED_HEIGHT
                ? d.getEdgeHeights(layer,depth) : new heightMaps.ConstantHeightMap(layer.getFloorLevel());
        }
        getDistanceToWall(x,y) { return Math.fround(this.wall.getHeight(x,y)); }
        ledge(depth,x,y) {
            const dist=y===undefined?Math.fround(x):Math.fround(this.getDistanceToWall(x,y)-1);
            if (dist>depth) return 0;
            const a=Math.fround(depth-dist);
            return round(depth-Math.sqrt(Math.fround(Math.imul(depth,depth)-Math.fround(a*a))));
        }
        calculateTopLedgeHeight(x,y) { return this.ledge(this.layer.getRoofWallDepth(),x,y); }
        calculateBottomLedgeHeight(x,y) { return this.ledge(this.layer.getFloorWallDepth(),x,y); }
        calculateFloorLevel(x,y,z,min,max) { return this.level("floor",x,y,z,min,max); }
        calculateRoofLevel(x,y,z,min,max,floor) { return this.level("roof",x,y,z,min,max,floor); }
        level(key,x,y,z,min,max,floor) {
            const l=this.layer.read(), mode=l[key+"Mode"], value=l[key+"Level"];
            const limit=n=>clamp(l[key+"Min"],n|0,l[key+"Max"]);
            let level;
            if (mode===Mode.CONSTANT_DEPTH) level=limit(z-value);
            else if (mode===Mode.INVERTED_DEPTH) level=limit(value-(z-value));
            else if (mode===Mode.FIXED_HEIGHT) level=value;
            else if (mode===Mode.CUSTOM_DIMENSION && key==="floor") return clamp(min,this.floor?this.floor.getIntHeightAt(x,y):32,max);
            else if (mode===Mode.FIXED_HEIGHT_ABOVE_FLOOR && key==="roof") level=limit(floor+value);
            else throw new Error("Unsupported "+key+" mode");
            if (this[key+"Noise"]) level=(level+Math.trunc(this[key+"Noise"](x,y))-this[key+"Offset"])|0;
            return clamp(min,level,max);
        }
        calculateBottomLevel(x,y,min,max,floor,distance) {
            const l=this.layer.read(), ratio=Math.fround(Math.fround(distance)/l.roofWallDepth);
            let m;
            switch(l.bottomEdgeShape) {
                case EdgeShape.LINEAR: m=Math.min(1,ratio); break;
                case EdgeShape.ROUNDED: m=Math.min(1,Math.sqrt(ratio)); break;
                case EdgeShape.SHEER: m=1; break;
                default: throw new Error("UnsupportedOperationException");
            }
            const noise=this.roofNoise?this.roofNoise(x,y)-this.roofOffset:0;
            if (l.roofMode===Mode.FIXED_HEIGHT) {
                const h=m>=1?l.roofLevel:this.edge.getHeight(x,y)*(1-m)+l.roofLevel*m;
                return round(clamp(min,h+noise*m,max));
            }
            if (l.roofMode!==Mode.FIXED_HEIGHT_ABOVE_FLOOR) throw new Error("Unsupported roof mode");
            return round(clamp(min,clamp(l.roofMin,floor-m*l.roofLevel,l.roofMax)+noise*m,max));
        }
    }
    const prefix="org.pepsoft.worldpainter.layers.tunnel.TunnelLayer";
    types.set(prefix,TunnelLayer);
    types.set(prefix+"Helper",TunnelLayerHelper);
    for (const [name,type] of Object.entries({LayerSettings,Mode,LayerMode,FillMode,EdgeShape})) {
        TunnelLayer[name]=type;
        types.set(prefix+"$"+name,type);
    }
    return {pending,TunnelLayer};
};
