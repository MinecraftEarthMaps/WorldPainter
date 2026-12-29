// SPDX-License-Identifier: GPL-3.0-or-later
// Script-facing BlockPropertiesCalculator. Its Box and chunk accessors use
// Minecraft coordinates. MinecraftWorld uses WorldPainter's height-last order.
globalThis.__blockCalculatorBindings=function({types,register,exporting,Material,platformBindings}) {
    const {Platform,Capability}=platformBindings;
    const pass=__blockPropertiesPass;
    delete globalThis.__blockPropertiesPass;
    function flags(platform,options,settings) {
        const skip=new Set(Array.from(options?.getStepsToSkip() ?? [],String));
        const lighting=!skip.has("LIGHTING") && platform.capabilities.contains(Capability.PRECALCULATED_LIGHT);
        const sky=lighting && settings.isCalculateSkyLight(), block=lighting && settings.isCalculateBlockLight();
        const distance=!skip.has("LEAVES") && platform.capabilities.contains(Capability.LEAF_DISTANCES)
            && settings.isCalculateLeafDistance();
        return {sky,block,distance};
    }
    const facts=new WeakMap();
    function describe(m) {
        let data=facts.get(m);
        if (!data) {
            data={opaque:m.opaque,opacity:m.opacity,wet:m.containsWater(),water:m.isNamed("minecraft:water"),
                empty:m.empty,emission:m.blockLight,receives:m.receivesLight,support:m.sustainsLeaves,
                leaf:m.leafBlock,persistent:m.properties.persistent==="true",
                distance:m.isPropertySet("distance") ? Number(m.properties.distance) : null};
            facts.set(m,data);
        }
        return data;
    }
    class BlockPropertiesCalculator {
        constructor(world,platform,options,settings) {
            const enabled=flags(platform,options,settings);
            if (!(enabled.sky || enabled.block || enabled.distance)) throw new RangeError("Nothing to do");
            this.world=world;
            this.config={...enabled,remove:enabled.distance && settings.isRemoveFloatingLeaves(),
                min:world.getMinHeight(),max:world.getMaxHeight(),
                water:platform.getAttribute(Platform.ATTRIBUTE_WATER_OPACITY)};
            this.area=null;
        }
        static isBlockPropertiesPassNeeded(platform,options,settings) {
            const {sky,block,distance}=flags(platform,options,settings);
            return sky || block || distance;
        }
        getClass() { return BlockPropertiesCalculator; }
        getDirtyArea() { return this.area; }
        chunk(x,z,editing=false) {
            const world=this.world;
            if (editing && world.getChunkForEditing) return world.getChunkForEditing(x,z);
            if (world.getChunk) return world.getChunk(x,z);
            // A script may supply only the world-coordinate callbacks.
            if (world.isChunkPresent && !world.isChunkPresent(x,z)) return null;
            return new (types.get(exporting+"VirtualChunk"))(world,x,z);
        }
        setDirtyArea(area) {
            this.area=area;
            this.original=area.clone();
            const x0=area.getX1()>>4, z0=area.getZ1()>>4;
            const x1=(area.getX2()-1)>>4, z1=(area.getZ2()-1)>>4;
            const width=x1-x0+1, depth=z1-z0+1;
            if (width<0 || depth<0) throw new RangeError("NegativeArraySizeException");
            const limits=new Int32Array(width*depth).fill(-2147483648);
            this.limit=(x,z)=>limits[(z-z0)*width+x-x0];
            for (let z=z0;z<=z1;z++) for (let x=x0;x<=x1;x++) {
                const chunk=this.chunk(x,z);
                if (chunk==null) continue;
                const top=Math.min(chunk.getHighestNonAirBlock()+15,this.config.max-1);
                for (let v=Math.max(z0,z-1);v<=Math.min(z1,z+1);v++)
                    for (let u=Math.max(x0,x-1);u<=Math.min(x1,x+1);u++) {
                        const i=(v-z0)*width+u-x0;
                        limits[i]=Math.max(limits[i],top);
                    }
            }
        }
        adapter(chunk,cx,cz,propagating=false) {
            const world=this.world, ox=cx<<4, oz=cz<<4;
            const local=(x,z)=>x>=0 && x<16 && z>=0 && z<16;
            return {...this.config,
                material(x,y,z) {
                    return describe(local(x,z) ? chunk.getMaterial(x,y,z)
                        : world.getMaterialAt((ox+x)|0,(oz+z)|0,y));
                },
                leaf(x,y,z,value) {
                    const m=value===0 ? Material.AIR : chunk.getMaterial(x,y,z);
                    const next=value===0 ? m : value<0 ? m.withoutProperty("distance") : m.withProperty("distance",value);
                    chunk.setMaterial(x,y,z,next);
                    return describe(propagating ? chunk.getMaterial(x,y,z) : next);
                },
                above(x,y,z) { return world.getSkyLightLevel((ox+x)|0,(oz+z)|0,y); },
                light(x,y,z,sky) {
                    const name=sky ? "getSkyLightLevel" : "getBlockLightLevel";
                    return local(x,z) ? chunk[name](x,y,z) : world[name]((ox+x)|0,(oz+z)|0,y);
                },
                set(x,y,z,sky,value) {
                    if (sky) chunk.setSkyLightLevel(x,y,z,value);
                    else chunk.setBlockLightLevel(x,y,z,value);
                    // Virtual chunks can delegate to no-op light setters.
                    // Only persisted changes should extend the next pass.
                    return !propagating || (sky ? chunk.getSkyLightLevel(x,y,z)
                        : chunk.getBlockLightLevel(x,y,z))===value;
                },
                height(x,z,h) { if (chunk.getHeight(x,z)!==h) chunk.setHeight(x,z,h); }
            };
        }
        firstPass(chunk) {
            if (arguments.length) {
                return Int32Array.from(pass(this.adapter(chunk,0,0),0,this.config.min,chunk.getHighestNonAirBlock()));
            }
            this.visit(1);
        }
        secondPass() { return this.visit(2); }
        finalise() { if (this.config.remove || this.config.sky) this.visit(3); }
        visit(stage) {
            const area=stage===3 ? this.original : this.area;
            const x1=(area.getX2()-1)>>4, z1=(area.getZ2()-1)>>4;
            const {min,max}=this.config;
            let first=max,last=min-1;
            for (let x=area.getX1()>>4;x<=x1;x++) for (let z=area.getZ1()>>4;z<=z1;z++) {
                const chunk=this.chunk(x,z,stage===3);
                if (chunk==null) continue;
                const top=stage===1 ? Math.max(min-1,Math.min(chunk.getHighestNonAirBlock(),area.getY2()))
                    : Math.min(area.getY2()-1,this.limit(x,z));
                const [low,high]=pass(this.adapter(chunk,x,z,stage===2),stage,area.getY1(),top);
                first=Math.min(first,low);
                last=Math.max(last,high);
            }
            if (stage!==2 || first>last) return false;
            area.setY1(Math.max(min,first-1));
            area.setY2(Math.min(max,last+2));
            return true;
        }
    }
    register(exporting+"BlockPropertiesCalculator",BlockPropertiesCalculator);
    return BlockPropertiesCalculator;
};
