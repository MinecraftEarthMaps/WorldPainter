// SPDX-License-Identifier: GPL-3.0-or-later
// Direct script calls can supply a MinecraftWorld with observable callbacks.
// Normal region exports use the native renderer in objects/render.rs.
globalThis.__objectExporterBindings=function({types,enumType,Material,WPObject,Capability}) {
    const Placement=enumType(["NONE","FLOATING","ON_LAND"]);
    const sides=[[-1,0,Material.WEST,Material.EAST],[0,-1,Material.NORTH,Material.SOUTH],
        [1,0,Material.EAST,Material.WEST],[0,1,Material.SOUTH,Material.NORTH]];
    const solid=m=>m.solid && m.opaque;
    const connects=m=>m.connectingBlock || m.isNamed("minecraft:cobblestone_wall");
    function wouldConnect(a,b) {
        return !a.veryInsubstantial && !b.veryInsubstantial && (connects(a)||connects(b))
            && (a.name===b.name || solid(a) || solid(b));
    }
    function placeBlock(world,x,y,z,m,decay,wetLeaves,connect,manage) {
        if (m.leafBlock && decay!==WPObject.LEAF_DECAY_NO_CHANGE)
            m=m.withProperty(Material.PERSISTENT,decay!==WPObject.LEAF_DECAY_ON);
        const existing=world.getMaterialAt(x,y,z), wet=existing.containsWater();
        if (manage && (existing.translucent || existing.hasProperty(Material.WATERLOGGED))
                && (m.leafBlock ? wetLeaves : m.hasProperty(Material.WATERLOGGED)))
            m=m.withProperty(Material.WATERLOGGED,wet);
        let reverse=0;
        if (connect && (m.connectingBlock || solid(m))) {
            const connecting=m.connectingBlock;
            for (let i=0;i<sides.length;i++) {
                const [dx,dy,key]=sides[i];
                if (wouldConnect(m,world.getMaterialAt(x+dx|0,y+dy|0,z))) {
                    if (connecting) m=m.withProperty(key,true);
                    reverse|=1<<i;
                }
            }
        }
        if (m.veryInsubstantial && wet && !m.containsWater() && !m.empty) return;
        world.setMaterialAt(x,y,z,m);
        // EnumSet iteration starts at NORTH, unlike the initial WEST probe.
        if (reverse) for (const i of [1,2,3,0]) if (reverse & (1<<i)) {
            const [dx,dy,,key]=sides[i], nx=x+dx|0, ny=y+dy|0;
            const neighbour=world.getMaterialAt(nx,ny,z);
            if (neighbour.connectingBlock) world.setMaterialAt(nx,ny,z,neighbour.withProperty(key,true));
        }
    }
    function isSane(obj,x,y,z,min,max) {
        const d=obj.getDimensions(), o=obj.getOffset();
        return x+o.x>=-2147483648 && x+o.x+d.x-1<=2147483647
            && y+o.y>=-2147483648 && y+o.y+d.y-1<=2147483647
            && z+o.z<max && z+o.z+d.z-1>=min;
    }
    function isRoom(world,dimension,obj,x,y,z,placement) {
        const d=obj.getDimensions(), o=obj.getOffset(), mode=obj.getAttribute(WPObject.ATTRIBUTE_COLLISION_MODE);
        const min=world.getMinHeight(), max=world.getMaxHeight(), top=z+o.z+d.z-1;
        const collide=!obj.getAttribute(WPObject.ATTRIBUTE_SPAWN_ON_WATER_NO_COLLIDE);
        const floor=min+(dimension.isBottomless()?0:1);
        if (top<min || top>=max) return false;
        const floating=placement===Placement.FLOATING, ignore=mode===WPObject.COLLISION_MODE_NONE;
        if (!floating && (placement!==Placement.ON_LAND || ignore)) return true;
        for (let dx=0;dx<d.x;dx++) for (let dy=0;dy<d.y;dy++) {
            const wx=x+dx+o.x|0, wy=y+dy+o.y|0;
            const terrain=floating ? dimension.getIntHeightAt(wx,wy) : null;
            for (let dz=0;dz<d.z;dz++) {
                if (!obj.getMask(dx,dy,dz)) continue;
                const m=obj.getMaterial(dx,dy,dz);
                if (m.veryInsubstantial) continue;
                const wz=z+dz+o.z|0;
                if (wz<floor || wz>=max) return false;
                if (wz<=(terrain ?? dimension.getIntHeightAt(wx,wy))) {
                    if (floating && collide) return false;
                    continue;
                }
                if (ignore) continue;
                const old=world.getMaterialAt(wx,wy,wz);
                if (mode===WPObject.COLLISION_MODE_ALL) {
                    if (!(floating ? old.isNamed("minecraft:air") : old.empty)
                            && !old.isNamedOneOf("minecraft:water","minecraft:lava")) return false;
                } else if (!old.veryInsubstantial) return false;
                for (const [sx,sy] of sides)
                    if (wouldConnect(m,world.getMaterialAt(wx+sx|0,wy+sy|0,wz))) return false;
            }
        }
        return true;
    }
    function render(world,dimension,platform,obj,x,y,z,obliterate,inverted) {
        const d=obj.getDimensions(), o=obj.getOffset(), min=world.getMinHeight(), max=world.getMaxHeight();
        if (((inverted ? z-o.z : z+o.z+d.z-1)|0)>=max) return;
        const underground=!inverted && obj.getAttribute(WPObject.ATTRIBUTE_UNDERGROUND_MODE);
        const decay=obj.getAttribute(WPObject.ATTRIBUTE_LEAF_DECAY_MODE);
        const floor=min+(inverted || dimension.isBottomless() || obliterate ? 0 : 1);
        let replace=null;
        if (obj.hasAttribute(WPObject.ATTRIBUTE_REPLACE_WITH_AIR_MATERIAL))
            replace=obj.getAttribute(WPObject.ATTRIBUTE_REPLACE_WITH_AIR_MATERIAL);
        else if (obj.hasAttribute(WPObject.ATTRIBUTE_REPLACE_WITH_AIR)) {
            const ids=obj.getAttribute(WPObject.ATTRIBUTE_REPLACE_WITH_AIR);
            replace=Material.get(ids[0],ids[1]);
        }
        const extend=!inverted && obj.getAttribute(WPObject.ATTRIBUTE_EXTEND_FOUNDATION);
        const wetLeaves=platform.capabilities.contains(Capability.WATERLOGGED_LEAVES);
        const connect=obj.getAttribute(WPObject.ATTRIBUTE_CONNECT_BLOCKS) && platform.capabilities.contains(Capability.NAME_BASED);
        const manage=obj.getAttribute(WPObject.ATTRIBUTE_MANAGE_WATERLOGGED) && platform.capabilities.contains(Capability.NAME_BASED);
        const sign=inverted ? -1 : 1;
        for (let dx=0;dx<d.x;dx++) for (let dy=0;dy<d.y;dy++) {
            const wx=x+dx+o.x|0, wy=y+dy+o.y|0;
            const terrain=inverted ? null : dimension.getIntHeightAt(wx,wy);
            for (let dz=0;dz<d.z;dz++) {
                if (!obj.getMask(dx,dy,dz)) continue;
                const raw=obj.getMaterial(dx,dy,dz), m=raw===replace ? Material.AIR : raw;
                const wz=z+sign*(dz+o.z)|0;
                if (!inverted && wz<floor) continue;
                let write=obliterate;
                if (!write) {
                    const old=world.getMaterialAt(wx,wy,wz);
                    if (inverted || wz>terrain || underground===WPObject.COLLISION_MODE_NONE) write=old.veryInsubstantial;
                    else write=underground===WPObject.COLLISION_MODE_ALL ||
                        (underground===WPObject.COLLISION_MODE_SOLID && !m.veryInsubstantial);
                }
                if (write) placeBlock(world,wx,wy,wz,m,decay,wetLeaves,connect,manage);
                if (extend && dz===0 && terrain!==-2147483648 && wz>terrain && !m.veryInsubstantial)
                    for (let h=wz-1;h>=min && world.getMaterialAt(wx,wy,h).veryInsubstantial;h--)
                        placeBlock(world,wx,wy,h,m,decay,wetLeaves,connect,manage);
            }
        }
        for (const entity of obj.getEntities() ?? []) {
            const pos=entity.getRelPos(), h=z+sign*pos[1]+sign*o.z;
            if (h<min || h>=max) continue;
            entity.setUUID(types.get("java.util.UUID").randomUUID());
            world.addEntity(x+pos[0]+o.x,y+pos[2]+o.y,h,entity);
        }
        for (const tile of obj.getTileEntities() ?? []) {
            const tx=x+tile.getX()+o.x|0, ty=y+tile.getZ()+o.y|0, h=z+sign*(tile.getY()+o.z)|0;
            if (h>=min && h<max) world.addTileEntity(tx,ty,h,tile);
        }
    }
    class MinecraftWorld {
        constructor(callbacks) { Object.assign(this,callbacks); }
        markForUpdateWorld(x,y,height) {
            this.getChunkForEditing(x>>4,y>>4)?.markForUpdateChunk(x&15,height,y&15);
        }
    }
    types.set("org.pepsoft.worldpainter.exporting.MinecraftWorld",MinecraftWorld);
    class WPObjectExporter {
        static renderObject(world,dimension,platform,obj,x,y,z,obliterate=false) {
            render(world,dimension,platform,obj,x,y,z,obliterate,false);
        }
        static renderObjectInverted(world,platform,obj,x,y,z) {
            render(world,null,platform,obj,x,y,z,false,true);
        }
    }
    Object.assign(WPObjectExporter,{Placement,isSane,isRoom});
    const name="org.pepsoft.worldpainter.layers.exporters.WPObjectExporter";
    types.set(name,WPObjectExporter);
    types.set(name+"$Placement",Placement);
    types.set("org.pepsoft.worldpainter.util.WPObjectUtils",{wouldConnect,placeBlock});
};
