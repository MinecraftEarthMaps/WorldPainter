// SPDX-License-Identifier: GPL-3.0-or-later
// Writable chunk views for direct WPCore calls. Block palettes retain the
// Material instances passed by scripts, while the Rust volume owns the columns.
globalThis.__chunkBindings=function({types,Material,Chunk,MinecraftCoords,createBlocks,ArrayList,HashMap}) {
    const unsupported=()=>{throw new Error("UnsupportedOperationException");};
    class WritableChunk extends Chunk {
        constructor(x,z,min,max,kind) {
            super();
            if (max<=min) throw new RangeError("Empty build range");
            this.x=x|0; this.z=z|0; this.min=min; this.max=max;
            this.kind=kind;
            this.named=kind>=115;
            this.entities=new ArrayList();
            this.tiles=new ArrayList();
            this.heights=new Int32Array(256);
            this.maps=new HashMap();
            this.palette=[null,Material.AIR];
            this.indices=new Map([[Material.AIR,1]]);
            const [reset,read,write,highest]=createBlocks(max-min);
            reset([]);
            Object.assign(this,{read,write,highest});
            this.sky=new Map();
            this.light=new Map();
            this.highestSky=-2147483648;
            this.lightOn=kind!==0;
            this.inhabited=0n;
            this.setTerrainPopulated(this.named);
            this.biomes=null;
            this.ticks=new Set();
        }
        equals(other) {return other?.constructor===this.constructor && this.x===other.x && this.z===other.z;}
        hashCode() {
            const factor=this.kind ? 37 : 67, base=this.kind ? 3 : 7;
            return (Math.imul(factor,factor*base+this.x)+this.z)|0;
        }
        getxPos() {return this.x;}
        getzPos() {return this.z;}
        getCoords() {return new MinecraftCoords(this.x,this.z);}
        getMinHeight() {return this.min;}
        getMaxHeight() {return this.max;}
        isReadOnly() {return false;}
        getEntities() {return this.entities;}
        getTileEntities() {return this.tiles;}
        getInhabitedTime() {return this.inhabited;}
        setInhabitedTime(v) {if (this.kind) this.inhabited=BigInt(v);}
        isLightPopulated() {return this.lightOn;}
        setLightPopulated(v) {if (this.kind) this.lightOn=!!v;}
        isTerrainPopulated() {return this.named || this.populated;}
        setTerrainPopulated(v) {
            this.populated=!!v;
            this.status=v?"full":"liquid_carvers";
        }
        getHeight(x,z) {return this.named ? 62 : this.heights[x+16*z];}
        setHeight(x,z,h) {if (!this.named) this.heights[x+16*z]=this.kind ? h : h&255;}
        check(x,y,z) {
            if (x<0 || x>=16 || z<0 || z>=16 || y<this.min || y>=this.max)
                throw new RangeError("Chunk coordinates out of bounds");
        }
        getMaterial(x,y,z) {
            this.check(x,y,z);
            const material=this.palette[this.read(x,z,y-this.min)];
            return this.kind===12 && material.blockType===0 ? Material.AIR : material;
        }
        setMaterial(x,y,z,m) {
            this.check(x,y,z);
            if (!this.named) {
                if (m.blockType<0) throw new Error("Material has no numeric block ID: "+m);
                const id=m.blockType & (this.kind===12 ? 4095 : 255);
                m=id===0 && !m.data ? Material.AIR : Material.get(id,m.data&15);
            }
            if (!this.indices.has(m)) this.indices.set(m,this.palette.push(m)-1);
            this.write(x,z,y-this.min,this.indices.get(m));
        }
        getHighestNonAirBlock(x,z) {
            if (arguments.length) {
                if (!this.named) {
                    // Legacy chunks scan the low ID byte, ignoring metadata and Add.
                    for (let y=this.max-1;y>=this.min;y--) if (this.getBlockType(x,y,z)&255) return y;
                    return -2147483648;
                }
                const level=this.highest(x,z,true);
                return level==null ? -2147483648 : this.min+level;
            }
            let result=-2147483648;
            for (let i=0;i<16;i++) for (let j=0;j<16;j++) result=Math.max(result,this.getHighestNonAirBlock(i,j));
            return result;
        }
        getBlockType(x,y,z) {return this.getMaterial(x,y,z).blockType;}
        getDataValue(x,y,z) {
            this.check(x,y,z);
            return this.palette[this.read(x,z,y-this.min)].data;
        }
        setBlockType(x,y,z,id) {
            if (this.named) unsupported();
            this.setMaterial(x,y,z,Material.get(id,this.getDataValue(x,y,z)));
        }
        setDataValue(x,y,z,data) {
            if (this.named) unsupported();
            this.setMaterial(x,y,z,Material.get(this.getBlockType(x,y,z),data));
        }
        getBlockLightLevel(x,y,z) {return this.light.get(y*256+z*16+x) ?? 0;}
        setBlockLightLevel(x,y,z,v) {
            this.check(x,y,z);
            this.light.set(y*256+z*16+x,v&15);
        }
        getSkyLightLevel(x,y,z) {
            const section=this.sky.get(y>>4);
            if (section) return section[(y&15)*256+z*16+x];
            return this.kind && (!this.named || (y>>4)>this.highestSky) ? 15 : 0;
        }
        setSkyLightLevel(x,y,z,v) {
            this.check(x,y,z);
            const level=y>>4;
            if (!this.sky.has(level)) {
                const initial=this.getSkyLightLevel(x,y,z);
                if (initial===v) return;
                this.sky.set(level,new Uint8Array(4096).fill(initial));
                this.highestSky=Math.max(level,this.highestSky);
            }
            this.sky.get(level)[(y&15)*256+z*16+x]=v&15;
        }
        markForUpdateChunk(x,y,z) {
            if (!this.named) return;
            const m=this.getMaterial(x,y,z);
            if (!m.containsWater() && !m.isNamed("minecraft:lava")) unsupported();
            this.ticks.add(y*256+z*16+x);
        }
    }
    class MCRegionChunk extends WritableChunk {
        constructor(x,z,max) {super(x,z,0,max,0);}
    }
    // Anvil chunks also implement MinecraftWorld, with the height argument last.
    class AnvilChunk extends WritableChunk {
        getBlockTypeAt(x,y,h) {return this.getBlockType(x,h,y);}
        getDataAt(x,y,h) {return this.getDataValue(x,h,y);}
        getMaterialAt(x,y,h) {return this.getMaterial(x,h,y);}
        setBlockTypeAt(x,y,h,id) {this.setBlockType(x,h,y,id);}
        setDataAt(x,y,h,v) {this.setDataValue(x,h,y,v);}
        setMaterialAt(x,y,h,m) {this.setMaterial(x,h,y,m);}
        isChunkPresent(x,z) {return this.x===x && this.z===z;}
        getChunk(x,z) {return this.isChunkPresent(x,z) ? this : null;}
        getChunkForEditing(x,z) {return this.getChunk(x,z);}
        addChunk() {unsupported();}
        addEntity(x,y,h,entity) {
            const copy=entity.clone();
            copy.setPos([x,h,y]);
            this.entities.add(copy);
        }
        addTileEntity(x,y,h,entity) {
            const copy=entity.clone();
            copy.setX(x);
            copy.setY(h);
            copy.setZ(y);
            this.tiles.add(copy);
        }
        close() {}
    }
    const World=types.get("org.pepsoft.worldpainter.exporting.MinecraftWorld");
    AnvilChunk.prototype.markForUpdateWorld=World.prototype.markForUpdateWorld;
    Object.defineProperty(World,Symbol.hasInstance,{value:function(value) {
        return (this===World && value instanceof AnvilChunk) || Function.prototype[Symbol.hasInstance].call(this,value);
    }});
    function biomeIndex(buffer,index) {
        index|=0;
        if (index<0 || index>=buffer.length)
            throw new RangeError("ArrayIndexOutOfBoundsException: Index "+index+" out of bounds for length "+buffer.length);
        return index;
    }
    class MC12AnvilChunk extends AnvilChunk {
        constructor(x,z,max) {super(x,z,0,max,12);}
        isBiomesSupported() {return true;}
        isBiomesAvailable() {return this.biomes!=null;}
        getBiome(x,z) {return this.biomes[biomeIndex(this.biomes,x+z*16)];}
        setBiome(x,z,id) {
            this.biomes ??= new Uint8Array(256);
            this.biomes[biomeIndex(this.biomes,x+z*16)]=id;
        }
    }
    class NamedChunk extends AnvilChunk {
        getStatus() {return this.status;}
        setStatus(v) {this.status=String(v);}
        getHeightMaps() {return this.maps;}
    }
    class MC115AnvilChunk extends NamedChunk {
        constructor(x,z,max) {super(x,z,0,max,115);}
        is3DBiomesSupported() {return true;}
        is3DBiomesAvailable() {return this.biomes!=null && this.biomes.length>0;}
        get3DBiome(x,y,z) {
            const index=(x+4*z+16*y)|0;
            return index>=0 && index<this.biomes.length ? this.biomes[index] : 1;
        }
        set3DBiome(x,y,z,id) {
            this.biomes ??= new Int32Array(16*(this.max>>2));
            this.biomes[biomeIndex(this.biomes,x+4*z+16*y)]=id;
        }
    }
    class MC118AnvilChunk extends NamedChunk {
        constructor(x,z,min,max) {super(x,z,min,max,118);this.biomes=new Map();}
        isNamedBiomesSupported() {return true;}
        isNamedBiomesAvailable() {return true;}
        biomeSection(y) {
            const section=y>>2;
            const underground=(-this.min)>>4;
            if (section+underground<0 || section>=(this.max>>4))
                throw new RangeError("ArrayIndexOutOfBoundsException: Index "+(section+underground)+" out of bounds for length "+((this.max>>4)+underground));
            return section;
        }
        getNamedBiome(x,y,z) {
            const cells=this.biomes.get(this.biomeSection(y));
            if (cells==null) return null;
            return typeof cells==="string" ? cells : cells[biomeIndex(cells,x|(z<<2)|((y&3)<<4))];
        }
        setNamedBiome(x,y,z,name) {
            if (name==null) throw new TypeError("NullPointerException: biome");
            name=String(name);
            const section=this.biomeSection(y);
            let cells=this.biomes.get(section);
            // MC118AnvilChunk stores a single biome until a different one is written.
            if (cells==null) this.biomes.set(section,name);
            else if (cells!==name) {
                if (typeof cells==="string") {
                    cells=new Array(64).fill(cells);
                }
                cells[biomeIndex(cells,x|(z<<2)|((y&3)<<4))]=name;
                this.biomes.set(section,cells);
            }
        }
    }
    for (const type of [MCRegionChunk,MC12AnvilChunk,MC115AnvilChunk,MC118AnvilChunk]) {
        const name="org.pepsoft.minecraft."+type.name;
        type.getName=()=>name;
        type.getSimpleName=()=>type.name;
        type.isInstance=v=>v instanceof type;
        types.set(name,type);
    }
};
