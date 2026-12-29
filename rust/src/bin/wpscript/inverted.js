// SPDX-License-Identifier: GPL-3.0-or-later
// InvertedChunk uses Minecraft X/Y/Z. InvertedWorld has height last.
globalThis.__invertedBindings=function({types,Chunk,MinecraftWorld,Material}) {
    const reflection=globalThis.__reflection,ArrayList=types.get("java.util.ArrayList");
    delete globalThis.__reflection;
    function initialise(view,source,delta,platform) {
        const min=source.getMinHeight(),max=source.getMaxHeight();
        const [axis,reflect,cell,highest]=reflection(min,max,delta);
        Object.assign(view,{source,delta,platform,min,max,axis,reflect,cell,highest});
    }
    function entityCopy(entity,axis) {
        const copy=entity.clone(),pos=copy.getPos();
        pos[1]=axis-pos[1];
        copy.setPos(pos);
        return copy;
    }
    class InvertedChunk extends Chunk {
        constructor(chunk,delta,platform) {
            super();
            initialise(this,chunk,delta,platform);
        }
        getHeight(x,z) {return this.reflect(this.source.getHeight(x,z));}
        setHeight(x,z,h) {this.source.setHeight(x,z,this.reflect(h));}
        markForUpdateChunk(x,y,z) {this.source.markForUpdateChunk(x,this.reflect(y),z);}
        getHighestNonAirBlock(x,z) {
            if (arguments.length) return this.highest(null,y=>!this.source.getMaterial(x,y,z).air);
            return this.highest(null,y=>{
                for (let a=0;a<16;a++) for (let b=0;b<16;b++)
                    if (!this.source.getMaterial(a,y,b).air) return true;
                return false;
            });
        }
        getEntities() {
            const source=this.source.getEntities();
            if (source==null) return null;
            return new ArrayList(Array.from(source,e=>entityCopy(e,this.axis)));
        }
        getTileEntities() {
            const source=this.source.getTileEntities();
            if (source==null) return null;
            const result=new ArrayList();
            for (const e of source) {
                const copy=e.clone(),y=this.reflect(copy.getY());
                if (y<this.min || y>=this.max) continue;
                copy.setY(y);
                result.add(copy);
            }
            return result;
        }
    }
    for (const method of ["getxPos","getzPos","getCoords","isTerrainPopulated","setTerrainPopulated",
        "isReadOnly","isLightPopulated","setLightPopulated","getInhabitedTime","setInhabitedTime",
        "isBiomesSupported","isBiomesAvailable","is3DBiomesSupported","is3DBiomesAvailable",
        "isNamedBiomesSupported","isNamedBiomesAvailable","getBiome","setBiome"]) {
        InvertedChunk.prototype[method]=function(...args) {return this.source[method](...args);};
    }
    for (const kind of ["3DBiome","NamedBiome"]) {
        const named=kind==="NamedBiome";
        InvertedChunk.prototype["get"+kind]=function(x,y,z) {
            return this.source["get"+kind](x,this.cell(y,named,false),z);
        };
        InvertedChunk.prototype["set"+kind]=function(x,y,z,value) {
            const cell=this.cell(y,named,true);
            if (cell!=null) this.source["set"+kind](x,cell,z,value);
        };
    }
    class InvertedWorld extends MinecraftWorld {
        constructor(world,delta,platform) {
            super();
            initialise(this,world,delta,platform);
        }
        isChunkPresent(x,y) {return this.source.isChunkPresent(x,y);}
        addChunk() {throw new Error("UnsupportedOperationException");}
        getChunk(x,z) {
            const c=this.source.getChunk(x,z);
            return c==null ? null : new InvertedChunk(c,this.delta,this.platform);
        }
        getChunkForEditing(x,z) {
            const c=this.source.getChunkForEditing(x,z);
            return c==null ? null : new InvertedChunk(c,this.delta,this.platform);
        }
        getHighestNonAirBlock(x,y) {
            return this.highest(this.source.getHighestNonAirBlock(x,y),h=>this.source.getMaterialAt(x,y,h)!==Material.AIR);
        }
        addEntity(x,y,h,entity) {
            this.source.addEntity(x,y,this.axis-h,entityCopy(entity,this.axis));
        }
        addTileEntity(x,y,h,entity) {
            if (h>this.axis) return;
            const copy=entity.clone();
            copy.setY(this.reflect(copy.getY()));
            this.source.addTileEntity(x,y,this.reflect(h),copy);
        }
        close() {}
    }
    for (const type of [InvertedChunk,InvertedWorld]) {
        const world=type===InvertedWorld, name="org.pepsoft.worldpainter.exporting."+type.name;
        type.getName=()=>name;
        type.getSimpleName=()=>type.name;
        type.isInstance=value=>value instanceof type;
        type.prototype.getClass=function(){return type;};
        type.prototype.getMinHeight=function(){return this.min;};
        type.prototype.getMaxHeight=function(){return this.max;};
        types.set(name,type);
        const fields=world ? ["BlockTypeAt","DataAt","MaterialAt"] : ["BlockType","DataValue","Material"];
        for (const key of [...fields,"SkyLightLevel","BlockLightLevel"]) {
            const material=key.startsWith("Material"),sky=key==="SkyLightLevel";
            type.prototype["get"+key]=function(x,y,z) {
                const h=this.reflect(world ? z : y);
                if (h<this.min || h>=this.max) {
                    if (material) return Material.AIR;
                    return sky && (world || h>=this.max) ? 15 : 0;
                }
                const value=world ? this.source["get"+key](x,y,h) : this.source["get"+key](x,h,z);
                return material ? value.invert(this.platform) : value;
            };
            type.prototype["set"+key]=function(x,y,z,value) {
                const h=this.reflect(world ? z : y);
                if (h<this.min || h>=this.max) return;
                if (material) value=value.invert(this.platform);
                if (world) this.source["set"+key](x,y,h,value);
                else this.source["set"+key](x,h,z,value);
            };
        }
    }
};
