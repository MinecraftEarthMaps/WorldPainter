// SPDX-License-Identifier: GPL-3.0-or-later
// Script views of WPCore MinecraftWorldObject and VirtualChunk.
globalThis.__volumeBindings=function({types,Point3i,Rectangle,Material,WPObject,Model,Plant,MinecraftCoords}) {
    const createBlocks=__blockVolume;
    delete globalThis.__blockVolume;
    const MinecraftWorld=types.get("org.pepsoft.worldpainter.exporting.MinecraftWorld");
    const {wouldConnect}=types.get("org.pepsoft.worldpainter.util.WPObjectUtils");
    const axes=["x","y","z"];
    class Box {
        constructor(x1=0,x2=0,y1=0,y2=0,z1=0,z2=0) {
            Object.assign(this,{x1:x1|0,x2:x2|0,y1:y1|0,y2:y2|0,z1:z1|0,z2:z2|0});
            this.normalise();
        }
        normalise() {
            for (const axis of axes) {
                const lo=axis+"1", hi=axis+"2";
                if (this[lo]>this[hi]) [this[lo],this[hi]]=[this[hi],this[lo]];
            }
        }
        clone() { return Object.assign(new Box(),this); }
        getWidth() { return Math.abs(this.x2-this.x1|0)|0; }
        getLength() { return Math.abs(this.y2-this.y1|0)|0; }
        getHeight() { return Math.abs(this.z2-this.z1|0)|0; }
        getVolume() { return Math.imul(Math.imul(this.getWidth(),this.getLength()),this.getHeight()); }
        getSurface() {
            const w=this.getWidth(), l=this.getLength(), h=this.getHeight();
            return (Math.imul(w,h)+Math.imul(l,h)+Math.imul(w,l))<<1;
        }
        translate(x,y,z) {
            this.x1=this.x1+x|0;
            this.x2=this.x2+x|0;
            this.y1=this.y1+y|0;
            this.y2=this.y2+y|0;
            this.z1=this.z1+z|0;
            // The bundled Utils.jar adds the final delta to x2.
            this.x2=this.x2+z|0;
        }
        encompass(other) {
            this.normalise();
            other.normalise();
            for (const a of axes) {
                this[a+"1"]=Math.min(this[a+"1"],other[a+"1"]);
                this[a+"2"]=Math.max(this[a+"2"],other[a+"2"]);
            }
        }
        intersect(other) {
            this.normalise();
            other.normalise();
            if (axes.some(a=>other[a+"1"]>=this[a+"2"] || other[a+"2"]<=this[a+"1"])) {
                for (const a of axes) this[a+"2"]=this[a+"1"];
            } else {
                // Both endpoints use the greater value in the SDK.
                for (const a of axes) for (const n of [1,2]) this[a+n]=Math.max(this[a+n],other[a+n]);
            }
        }
        isEmpty() { return this.x1===this.x2 && this.y1===this.y2 && this.z1===this.z2; }
        containsXY(x,y) { return x>=this.x1 && x<this.x2 && y>=this.y1 && y<this.y2; }
        contains(x,y,z) { return this.containsXY(x,y) && z>=this.z1 && z<this.z2; }
        getFootPrint() {
            this.normalise();
            return new Rectangle(this.x1,this.y1,this.x2-this.x1,this.y2-this.y1);
        }
        expand(n) {
            this.normalise();
            for (const a of axes) {
                this[a+"1"]=this[a+"1"]-n|0;
                this[a+"2"]=this[a+"2"]+n|0;
            }
        }
        toString() { return "["+[this.x1,this.y1,this.z1]+" -> "+[this.x2,this.y2,this.z2]+"]"; }
    }
    for (const a of axes) for (const n of [1,2]) {
        const key=a+n;
        Box.prototype["get"+key.toUpperCase()]=function(){return this[key];};
        Box.prototype["set"+key.toUpperCase()]=function(v){this[key]=v|0;};
    }
    function unsupported() { throw new Error("UnsupportedOperationException: Not supported"); }
    class Chunk {
        constructor(callbacks) { Object.assign(this,callbacks); }
        getMinHeight() { return 0; }
        markForUpdateChunk() {}
    }
    for (const kind of ["","3D","Named"]) {
        for (const suffix of ["Supported","Available"]) Chunk.prototype["is"+kind+"Biomes"+suffix]=()=>false;
        for (const op of ["get","set"]) Chunk.prototype[op+kind+"Biome"]=unsupported;
    }
    __chunkBindings({types,Material,Chunk,MinecraftCoords,createBlocks,ArrayList:types.get("java.util.ArrayList"),HashMap:types.get("java.util.HashMap")});
    delete globalThis.__chunkBindings;
    __invertedBindings({types,Chunk,MinecraftWorld,Material});
    delete globalThis.__invertedBindings;
    class VirtualChunk extends Chunk {
        constructor(world,x,z) {
            super();
            this.world=world;
            this.dx=x<<4;
            this.dz=z<<4;
        }
        getxPos() { return this.dx>>4; }
        getzPos() { return this.dz>>4; }
        getCoords() { return new MinecraftCoords(this.getxPos(),this.getzPos()); }
        getHeight() { return this.world.getMinHeight(); }
        getMaxHeight() { return this.world.getMaxHeight(); }
        getEntities() { return null; }
        getTileEntities() { return null; }
        is3DBiomesSupported() { return true; }
        set3DBiome() {}
        isReadOnly() { return false; }
        isTerrainPopulated() { return false; }
        isLightPopulated() { return false; }
        getInhabitedTime() { return 0; }
        getHighestNonAirBlock(x,z) {
            if (arguments.length) return this.world.getHighestNonAirBlock(this.dx+x|0,this.dz+z|0);
            const limit=this.getMaxHeight()-1|0;
            let highest=-2147483648;
            for (let i=0;i<16;i++) for (let j=0;j<16;j++) {
                const h=this.getHighestNonAirBlock(i,j);
                if (h>highest) {
                    if (h===limit) return h;
                    highest=h;
                }
            }
            return highest;
        }
    }
    for (const field of ["Height","TerrainPopulated","LightPopulated","InhabitedTime"])
        VirtualChunk.prototype["set"+field]=unsupported;
    // Chunk coordinates are Minecraft x,y,z. World coordinates are x,z,height.
    for (const [local,world] of Object.entries({Material:"MaterialAt",BlockType:"BlockTypeAt",
        DataValue:"DataAt",BlockLightLevel:"BlockLightLevel",SkyLightLevel:"SkyLightLevel"})) {
        VirtualChunk.prototype["get"+local]=function(x,y,z) {
            return this.world["get"+world](this.dx+x|0,this.dz+z|0,y|0);
        };
        VirtualChunk.prototype["set"+local]=function(x,y,z,value) {
            this.world["set"+world](this.dx+x|0,this.dz+z|0,y|0,value);
        };
    }

    class MinecraftWorldObject extends MinecraftWorld {
        constructor(name,volume,maxHeight,waterLevel,lowest=null,offset=new Point3i()) {
            super();
            const size=[volume.getWidth(),volume.getLength(),volume.getHeight()];
            if (size.some(n=>n<0)) throw new RangeError("NegativeArraySizeException");
            Object.assign(this,{name:String(name),volume,maxHeight:maxHeight|0,waterLevel:waterLevel|0,
                lowest,offset,dx:volume.x1,dy:volume.y1,dz:volume.z1,size,dimensions:new Point3i(...size)});
            const [reset,read,write,highest,sync]=createBlocks(size[2]);
            this.blocks={reset,read,write,highest,sync,revision:0};
            this.reset();
        }
        materialId(m) {
            if (m==null) return 0;
            const {ids,palette}=this.blocks;
            if (!ids.has(m)) ids.set(m,palette.push(m)-1);
            return ids.get(m);
        }
        reset() {
            const b=this.blocks;
            if (this.size[0] && this.size[1] && this.lowest?.length>this.size[2])
                throw new RangeError("ArrayIndexOutOfBoundsException");
            b.palette=[null,Material.AIR];
            b.ids=new Map([[Material.AIR,1]]);
            b.revision++;
            b.reset(this.size[0] && this.size[1] ? Array.from(this.lowest ?? [],m=>this.materialId(m)) : []);
        }
        clone() {
            // Java clones only the outer array, so column edits remain shared.
            if (this.lowest==null) throw new TypeError("NullPointerException: lowestBlocks");
            const volume=this.volume.clone();
            const size=[volume.getWidth(),volume.getLength(),volume.getHeight()];
            return Object.assign(Object.create(MinecraftWorldObject.prototype),this,{volume,dx:volume.x1,
                dy:volume.y1,dz:volume.z1,dimensions:new Point3i(...size),lowest:this.lowest.slice(),offset:new Point3i(this.offset)});
        }
        getVolume() { return this.volume.clone(); }
        getWaterLevel() { return this.waterLevel; }
        getMinHeight() { return 0; }
        getMaxHeight() { return this.maxHeight; }
        check(x,y,z) {
            if (x<0 || x>=this.size[0] || y<0 || y>=this.size[1] || z<0 || z>=this.size[2])
                throw new RangeError("ArrayIndexOutOfBoundsException");
        }
        getMaterial(x,y,z) {
            this.check(x,y,z);
            return this.blocks.palette[this.blocks.read(x,y,z)];
        }
        getMask(x,y,z) { return this.getMaterial(x,y,z)!=null; }
        getMaterialAt(x,y,z) {
            return this.volume.contains(x,y,z) ? this.getMaterial(x-this.dx,y-this.dy,z-this.dz) : Material.AIR;
        }
        setMaterialAt(x,y,z,m) {
            if (!this.volume.contains(x,y,z)) return;
            x-=this.dx; y-=this.dy; z-=this.dz;
            this.check(x,y,z);
            this.blocks.write(x,y,z,this.materialId(m));
            this.blocks.revision++;
        }
        getBlockTypeAt(x,y,z) { return this.getMaterialAt(x,y,z).blockType; }
        getDataAt(x,y,z) { return this.getMaterialAt(x,y,z).data; }
        getBlockLightLevel() { return 0; }
        getSkyLightLevel() { return 15; }
        setBlockLightLevel() {}
        setSkyLightLevel() {}
        markForUpdateWorld() {}
        addEntity() {}
        addTileEntity() {}
        close() {}
        isChunkPresent(x,y) { return this.volume.containsXY(x<<4,y<<4); }
        getChunk(x,z) { return new VirtualChunk(this,x,z); }
        getChunkForEditing(x,z) { return this.getChunk(x,z); }
        addChunk(chunk) {
            for (let x=0;x<16;x++) for (let z=0;z<16;z++) {
                const wx=(chunk.getxPos()<<4)|x, wy=(chunk.getzPos()<<4)|z;
                if (!this.volume.containsXY(wx,wy)) continue;
                const top=Math.min(chunk.getHighestNonAirBlock(x,z),this.dz+this.volume.getHeight()-1|0);
                for (let y=top;y>=this.dz;y--) this.setMaterialAt(wx,wy,y,chunk.getMaterial(x,y,z));
            }
        }
        getHighestNonAirBlock(x,y) {
            if (!this.volume.containsXY(x,y)) return -2147483648;
            const h=this.volume.getHeight();
            if (h===this.size[2] && h>0) {
                this.check(x-this.dx,y-this.dy,0);
                const top=this.blocks.highest(x-this.dx,y-this.dy,false);
                return top==null ? -2147483648 : top+this.dz|0;
            }
            for (let z=h-1;z>=0;z--) if (this.getMask(x-this.dx,y-this.dy,z)) return z+this.dz|0;
            return -2147483648;
        }
        getName() { return this.name; }
        getDimensions() { return this.dimensions; }
        getEntities() { return null; }
        getTileEntities() { return null; }
        prepareForExport() {}
        getAttributes() { return null; }
        hasAttribute() { return false; }
        getAttribute(key) { return key.key===WPObject.ATTRIBUTE_OFFSET.key ? this.offset : key.defaultValue; }
        getOffset() { return this.offset; }
        guestimateOffset() {
            const d=this.dimensions;
            for (let z=0;z<d.z;z++) {
                let lx=d.x,ly=d.y,hx=-1,hy=-1;
                for (let x=0;x<d.x;x++) for (let y=0;y<d.y;y++) if (this.getMask(x,y,z)) {
                    lx=Math.min(lx,x); ly=Math.min(ly,y); hx=x; hy=Math.max(hy,y);
                }
                if (hx>=0) return new Point3i(-(lx+hx)/2,-(ly+hy)/2,-z);
            }
            return null;
        }
        guessConnectBlocks() {
            let connect=false;
            const sides=[[-1,0,Material.WEST],[0,-1,Material.NORTH],[1,0,Material.EAST],[0,1,Material.SOUTH]];
            this.visitBlocks((obj,x,y,z,m)=>{
                if (!m.connectingBlock) return true;
                if (sides.some(([,,side])=>m.is(side))) { connect=false; return false; }
                for (const [dx,dy] of sides) {
                    const a=x+dx,b=y+dy;
                    if (a>=0 && b>=0 && a<this.dimensions.x && b<this.dimensions.y && this.getMask(a,b,z)
                            && wouldConnect(m,this.getMaterial(a,b,z))) connect=true;
                }
                return true;
            });
            if (connect) this.setAttribute(WPObject.ATTRIBUTE_CONNECT_BLOCKS,true);
        }
    }
    for (const method of ["setBlockTypeAt","setDataAt","setName","setAttribute","setAttributes"])
        MinecraftWorldObject.prototype[method]=unsupported;
    for (const method of ["visitBlocks","getAllMaterials","guessManageWaterlogged"])
        MinecraftWorldObject.prototype[method]=Model.prototype[method];
    for (const [name,type] of [
        ["org.pepsoft.util.Box",Box],["org.pepsoft.minecraft.Chunk",Chunk],
        ["org.pepsoft.minecraft.MinecraftCoords",MinecraftCoords],
        ["org.pepsoft.worldpainter.exporting.VirtualChunk",VirtualChunk],
        ["org.pepsoft.worldpainter.objects.MinecraftWorldObject",MinecraftWorldObject]
    ]) {
        type.getName=()=>name;
        type.getSimpleName=()=>type.name;
        type.isInstance=value=>value instanceof type;
        type.prototype.getClass=function(){return this.constructor;};
        types.set(name,type);
    }
    class BlockVisitor {
        constructor(visitor) {
            this.visitBlock=typeof visitor==="function" ? visitor : visitor.visitBlock.bind(visitor);
        }
    }
    const objectName="org.pepsoft.worldpainter.objects.WPObject";
    types.set(objectName+"$BlockVisitor",BlockVisitor);
    Object.assign(WPObject,{BlockVisitor,getName:()=>objectName,getSimpleName:()=>"WPObject",
        isInstance:value=>value instanceof Model || value instanceof Plant || value instanceof MinecraftWorldObject});
    Object.defineProperty(WPObject,"class",{value:WPObject});
    function decimal(n) {
        if (!Number.isFinite(n)) return String(n);
        if (Object.is(n,-0)) return "-0.0";
        if (n && (Math.abs(n)<0.001 || Math.abs(n)>=1e7)) {
            const [fraction,power]=n.toExponential().split("e");
            return (fraction.includes(".") ? fraction : fraction+".0")+"E"+Number(power);
        }
        return Number.isInteger(n) ? n+".0" : String(n);
    }
    function dump() {
        const d=this.getDimensions(), entities=new Map();
        for (const entity of this.getEntities() ?? []) {
            const [x,h,y]=Array.from(entity.getRelPos(),Math.floor);
            const key=[x,y,h].join();
            if (!entities.has(key)) entities.set(key,[]);
            entities.get(key).push(entity);
        }
        const border="+------".repeat(d.x)+"+";
        for (let z=0;z<d.z;z++) {
            const encountered=[];
            __print("X-->");
            for (let y=0;y<d.y;y++) {
                __print(border+(y===0?" Y":""));
                let line="|";
                for (let x=0;x<d.x;x++) {
                    const name=this.getMask(x,y,z) ? this.getMaterial(x,y,z).simpleName : "";
                    line+=name.slice(0,6).padStart(6)+"|";
                }
                __print(line+(y===0?" |":""));
                for (let row=0;row<2;row++) {
                    let line="|";
                    for (let x=0;x<d.x;x++) {
                        const entity=entities.get([x,y,z].join())?.[row];
                        if (entity) {
                            const id=entity.getId(), name=id.slice(id.indexOf(":")+1);
                            line+=encountered.push(entity)+":"+name.slice(0,4).padStart(4)+"|";
                        } else line+="      |";
                    }
                    __print(line+(y===0 && row===0?" v":""));
                }
            }
            __print(border+" Z: "+z);
            encountered.forEach((entity,i)=>{
                const tag=entity.toNBT();
                let text="*"+(i+1)+": "+entity.getId()+", relPos: ["+Array.from(entity.getRelPos(),decimal).join(", ")+"]";
                for (const key of ["facing","Facing"])
                    if (tag.containsTag(key)) text+=", "+key+": "+tag.getTag(key).getValue();
                __print(text);
            });
            __print("");
        }
    }
    for (const type of [Model,Plant,MinecraftWorldObject]) type.prototype.dump=dump;
    // Keep a native model only for objects submitted to a provider or wrapper.
    const submitted=new Map();
    function resolve(object) {
        if (!(object instanceof MinecraftWorldObject)) return object;
        const b=object.blocks, o=object.getOffset(), offset=[o.x,o.y,o.z];
        const previous=submitted.get(object);
        if (previous && previous.revision===b.revision && previous.offset===String(offset)) return previous.model;
        const info=b.sync(JSON.stringify([object.name,object.size,offset,b.palette,previous?.model.index]));
        const model=previous?.model ?? Model.from(...JSON.parse(info));
        submitted.set(object,{model,revision:b.revision,offset:String(offset)});
        return model;
    }
    return {resolve,flush(){for (const object of submitted.keys()) resolve(object);}};
};
