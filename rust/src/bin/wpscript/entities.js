// SPDX-License-Identifier: GPL-3.0-or-later
// WPObject entities retain mutable, typed JNBT tags. Only open these views
// for scripts that actually inspect the corresponding model.
globalThis.__entityBindings=function(call,HashMap,ArrayList,readOnlyList) {
    const classes=new Map();
    function register(name,type) {
        const short=name.slice(name.lastIndexOf(".")+1);
        Object.defineProperty(type,"name",{value:short});
        Object.assign(type,{getName:()=>name,getSimpleName:()=>short,isInstance:v=>v instanceof type});
        classes.set(name,type);
        return type;
    }
    class Tag {
        constructor(name) { this.name=String(name); }
        getName() { return this.name; }
        getClass() { return this.constructor; }
        getValue() { return this.value; }
        clone() { return decode(encode(this)); }
    }
    register("org.jnbt.Tag",Tag);
    const tags={};
    function define(kind,type) {
        type.kind=kind;
        tags[kind]=register("org.jnbt."+kind+"Tag",type);
    }
    const conversions={
        Byte:n=>(n<<24)>>24, Short:n=>(n<<16)>>16, Int:n=>n|0,
        Long:n=>BigInt.asIntN(64,BigInt(n)), Float:Math.fround, Double:Number, String,
        ByteArray:a=>a instanceof Int8Array ? a : Int8Array.from(a),
        IntArray:a=>a instanceof Int32Array ? a : Int32Array.from(a),
        LongArray:a=>a instanceof BigInt64Array ? a : BigInt64Array.from(a,BigInt)
    };
    for (const [kind,convert] of Object.entries(conversions)) {
        define(kind,class extends Tag {
            constructor(name,value) { super(name); this.value=convert(value); }
        });
    }
    class CompoundTag extends Tag {
        constructor(name,values=new HashMap()) {
            super(name);
            this.value=values instanceof HashMap ? values : new HashMap(values);
        }
        containsTag(key) { return this.value.has(String(key)); }
        getTag(key) { return this.value.get(String(key)); }
        setTag(key,tag) {
            if (tag==null) this.value.delete(String(key));
            else this.value.set(String(key),tag);
        }
    }
    class ListTag extends Tag {
        constructor(name,type,values) {
            super(name);
            this.type=type;
            this.value=readOnlyList(values);
        }
        getType() { return this.type; }
    }
    define("Compound",CompoundTag);
    define("List",ListTag);
    function encode(tag) {
        if (!(tag instanceof Tag)) throw new TypeError("Expected JNBT tag");
        const kind=tag.constructor.kind;
        let data=tag.getValue();
        switch(kind) {
            case "List": data=[tag.getType().kind,Array.from(data,encode)]; break;
            case "Compound": data=Array.from(data,([k,v])=>[String(k),encode(v)]); break;
            case "Long": data=String(data); break;
            case "Double": case "Float": data=Object.is(data,-0) ? "-0" : String(data); break;
            case "LongArray": data=Array.from(data,String); break;
            case "ByteArray": case "IntArray": data=Array.from(data); break;
        }
        return [tag.getName(),{[kind]:data}];
    }
    function decode([name,entry]) {
        const [[kind,value]]=Object.entries(entry);
        if (kind==="List") return new ListTag(name,tags[value[0]],value[1].map(decode));
        if (kind==="Compound") return new CompoundTag(name,new HashMap(value.map(([k,v])=>[k,decode(v)])));
        return new tags[kind](name,value);
    }

    class UUID {
        constructor(hi,lo) {
            this.hi=BigInt.asIntN(64,BigInt(hi));
            this.lo=BigInt.asIntN(64,BigInt(lo));
            Object.freeze(this);
        }
        static randomUUID() { return UUID.fromString(call("randomUUID")); }
        static fromString(text) {
            const parts=String(text).split("-");
            const widths=[8,4,4,4,12];
            if (parts.length!==5 || parts.some((s,i)=>!/^[0-9a-f]+$/i.test(s) || s.length>widths[i]))
                throw new Error("Invalid UUID string "+text);
            const bits=BigInt("0x"+parts.map((s,i)=>s.padStart(widths[i],"0")).join(""));
            return new UUID(bits>>64n,bits);
        }
        hashCode() {
            const bits=this.hi ^ this.lo;
            return Number(BigInt.asIntN(32,bits ^ (bits >> 32n)));
        }
        getMostSignificantBits() { return this.hi; }
        getLeastSignificantBits() { return this.lo; }
        equals(other) { return other instanceof UUID && this.hi===other.hi && this.lo===other.lo; }
        toString() {
            const s=[this.hi,this.lo].map(v=>BigInt.asUintN(64,v).toString(16).padStart(16,"0")).join("");
            return [s.slice(0,8),s.slice(8,12),s.slice(12,16),s.slice(16,20),s.slice(20)].join("-");
        }
    }
    register("java.util.UUID",UUID);
    class AbstractNBTItem {
        constructor(tag) { this.tag=tag; }
        toNBT() { return this.tag; }
        getClass() { return this.constructor; }
        clone() {
            const copy=Object.assign(Object.create(this.constructor.prototype),this,{tag:this.tag.clone()});
            if (this.relative) copy.relative=this.relative.slice();
            return copy;
        }
        read(key,fallback=null) { return this.tag.getTag(key)?.getValue() ?? fallback; }
        write(key,type,value) { this.tag.setTag(key,value==null ? null : new tags[type](key,value)); }
    }
    function vector(a,n,Type) {
        if (a?.length!==n) throw new Error("Expected "+n+" coordinates");
        return a instanceof Type ? a : Type.from(a);
    }
    function yaw(n) {
        const a=Math.fround(n)%360;
        return a<0 ? Math.fround(a+360) : a;
    }
    class Entity extends AbstractNBTItem {
        constructor(id) {
            super(new CompoundTag(""));
            if (id==null) throw new TypeError("Missing entity ID");
            this.write("id","String",id);
            this.write("Fire","Short",-20);
            this.write("Air","Short",300);
            this.write("OnGround","Byte",1);
            this.setPos([0,0,0]);
            this.setRot([0,0]);
            this.setVel([0,0,0]);
        }
        static fromNBT(tag,relative=null) {
            const id=tag.getTag("id")?.getValue();
            const type=id==="Painting" ? Painting : id==="Villager" ? Villager : id==="Player" ? Player : Entity;
            const e=Object.assign(Object.create(type.prototype),{tag});
            if (relative!=null) e.setRelPos(relative);
            return e;
        }
        getId() { return this.read("id"); }
        getRelPos() { return this.relative ?? new Float64Array(3); }
        setRelPos(a) { this.relative=vector(a,3,Float64Array); }
        numbers(key,n,Type) {
            const values=this.read(key);
            return values==null ? new Type(n) : Type.from(values,t=>t.getValue());
        }
        writeNumbers(key,cls,values) {
            this.tag.setTag(key,new ListTag(key,cls,Array.from(values,v=>new cls("",v))));
        }
        getPos() { return this.numbers("Pos",3,Float64Array); }
        setPos(values) {
            const pos=vector(values,3,Float64Array);
            this.writeNumbers("Pos",tags.Double,pos);
            if (this.tag.containsTag("TileX")) ["TileX","TileY","TileZ"].forEach((k,i)=>this.write(k,"Int",Math.floor(pos[i])));
        }
        getRot() { return this.numbers("Rotation",2,Float32Array); }
        setRot(a) { this.writeNumbers("Rotation",tags.Float,vector(a,2,Float32Array)); }
        getVel() { return this.numbers("Motion",3,Float64Array); }
        setVel(a) { this.writeNumbers("Motion",tags.Double,vector(a,3,Float64Array)); }
        getUUID() {
            const text=this.read("UUID");
            return typeof text==="string" ? UUID.fromString(text) : new UUID(this.read("UUIDMost",0n),this.read("UUIDLeast",0n));
        }
        setUUID(id) {
            this.write("UUIDMost","Long",id.getMostSignificantBits());
            this.write("UUIDLeast","Long",id.getLeastSignificantBits());
            this.tag.setTag("UUID",null);
        }
        facing(fn) {
            for (const [key,order] of [["facing",[0,1,2,3]],["Facing",[3,4,2,5]]]) {
                const i=order.indexOf(this.read(key));
                if (i>=0) this.write(key,"Byte",order[fn(i)&3]);
            }
        }
        rotate(steps) {
            const e=this.clone();
            steps|=0;
            if (steps!==0) {
                const rot=e.getRot();
                rot[0]=yaw(rot[0]+Math.fround(steps*90));
                e.setRot(rot);
                e.facing(i=>i+steps);
            }
            return e;
        }
        mirror(y) {
            const e=this.clone(),vel=e.getVel(),rot=e.getRot();
            vel[y ? 2 : 0]*=-1;
            e.setVel(vel);
            rot[0]=yaw((y ? 180 : 0)-rot[0]);
            e.setRot(rot);
            e.facing(i=>(y ? 2 : 0)-i);
            return e;
        }
    }
    class Mob extends Entity {
        constructor(id,relative) {
            super(id);
            if (id instanceof CompoundTag) {
                this.tag=id;
                if (relative!=null) this.setRelPos(relative);
                return;
            }
            this.setHealth(20);
            this.setAttackTime(0);
            this.setDeathTime(0);
            this.setHurtTime(0);
        }
    }
    class Player extends Mob {
        constructor(tag,relative) {
            if (tag instanceof CompoundTag) { super(tag,relative); return; }
            super("Player");
            this.tag.setTag("Inventory",new ListTag("Inventory",CompoundTag,[]));
            this.write("Score","Int",0);
            this.write("Dimension","Int",0);
        }
    }
    class Villager extends Mob {
        constructor(profession,relative) {
            if (profession instanceof CompoundTag) { super(profession,relative); return; }
            super("Villager");
            if (profession!=null) this.setProfession(profession);
        }
    }
    class Painting extends Entity {
        constructor(tag,relative) {
            super("Painting");
            if (tag instanceof CompoundTag) this.tag=tag;
            if (relative!=null) this.setRelPos(relative);
        }
    }
    class TileEntity extends AbstractNBTItem {
        constructor(id) {
            super(new CompoundTag(""));
            if (id==null) throw new TypeError("Missing tile entity ID");
            this.write("id","String",id);
        }
        static fromNBT(tag) {
            const id=tag.getTag("id")?.getValue() ?? tag.getTag("Id")?.getValue();
            const type=["Chest","minecraft:chest"].includes(id) ? Chest :
                ["Sign","minecraft:sign"].includes(id) ? Sign : TileEntity;
            return Object.assign(Object.create(type.prototype),{tag});
        }
        getId() { return this.read("id",this.read("Id")); }
    }
    class Sign extends TileEntity {
        constructor() { super("minecraft:sign"); }
        getText() { return [1,2,3,4].map(i=>JSON.parse(this.read("Text"+i)).text); }
        setText(...lines) {
            if (lines.length===1) lines=lines[0];
            if (lines.length<4) throw new Error("Expected four lines");
            for (let i=0;i<4;i++) this.write("Text"+(i+1),"String",JSON.stringify({text:lines[i]}));
        }
    }
    class InventoryItem extends AbstractNBTItem {
        constructor(id,...args) {
            super(id instanceof CompoundTag ? id : new CompoundTag(""));
            if (id instanceof CompoundTag) return;
            this.setId(id);
            if (args.length===3) this.setDamage(args.shift());
            this.setCount(args[0]);
            this.setSlot(args[1]);
        }
        setId(id) { this.write("id",typeof id==="string" ? "String" : "Short",id); }
        getTag() { return this.tag.getTag("tag"); }
        setTag(tag) { this.tag.setTag("tag",tag); }
    }
    class Chest extends TileEntity {
        constructor(platform) {
            super(platform?.id==="org.pepsoft.mcregion" ? "Chest" : "minecraft:chest");
            if (platform instanceof CompoundTag) this.tag=platform;
        }
        getItems() { return ArrayList.from(this.read("Items",[]),tag=>new InventoryItem(tag)); }
        setItems(items) { this.tag.setTag("Items",new ListTag("Items",CompoundTag,Array.from(items,i=>i.toNBT()))); }
    }
    for (const [type,fields] of [
        [Mob,["Health","DeathTime","HurtTime","AttackTime"].map(k=>[k,k,"Short"])],
        [Villager,[["Profession","Profession","Int"]]],
        [TileEntity,[["X","x","Int"],["Y","y","Int"],["Z","z","Int"]]],
        [Painting,[["TileX","TileX","Int"],["TileY","TileY","Int"],["TileZ","TileZ","Int"],["Dir","Dir","Byte"],["Motive","Motive","String"]]],
        [InventoryItem,[["Count","Count","Byte"],["Damage","Damage","Short"],["Slot","Slot","Byte"],["Type","id","Short"]]]
    ]) {
        for (const [suffix,key,kind] of fields) {
            type.prototype["get"+suffix]=function(){return this.read(key,kind==="String" ? null : 0);};
            type.prototype["set"+suffix]=function(v){this.write(key,kind,v);};
        }
    }
    for (const type of [AbstractNBTItem,Entity,Mob,Villager,Player,Painting,TileEntity,Sign,Chest,InventoryItem])
        register("org.pepsoft.minecraft."+type.name,type);

    // A script can mutate a nested tag, a primitive array, or the list
    // itself without calling a setter. Compare snapshots at export/save.
    const views=new Map();
    const owners=new Map();
    function group(model,tile) {
        const key=model.index+":"+tile;
        if (!owners.has(key)) owners.set(key,new Set([model.index]));
        return owners.get(key);
    }
    function cloned(model,copy) {
        // Structure and Schem shallow-copy both lists. Schematic builds
        // independent entity clones. BO3 shares only an already built cache.
        for (const tile of [true,false]) {
            const key=model.index+":"+tile;
            if (!["Structure","Schem","GenericObject"].includes(model.getClass?.().getSimpleName()) &&
                !(tile && model.modelClass==="org.pepsoft.worldpainter.layers.bo2.Bo3Object" && owners.has(key))) continue;
            const members=group(model,tile);
            members.add(copy.index);
            owners.set(copy.index+":"+tile,members);
        }
    }
    function snapshot(view) {
        return view.items.map(item=>({
            class:item.getClass().getName(),tag:encode(item.toNBT()),
            relative:item.relative ? Array.from(item.relative) : null,
            original:view.indices.get(item) ?? null
        }));
    }
    function get(model,tile) {
        const key=group(model,tile);
        if (views.has(key)) return views.get(key).items;
        const rows=call("modelEntities",model.index,tile);
        if (rows==null) return null;
        const items=ArrayList.from(rows,row=>{
            const tag=decode(row.tag);
            const item=tile ? TileEntity.fromNBT(tag) : Entity.fromNBT(tag,row.relative);
            const type=classes.get(row.class);
            if (type && (type===Mob || type.prototype instanceof Mob)) Object.setPrototypeOf(item,type.prototype);
            return item;
        });
        if (model.getClass?.().getSimpleName()==="Structure") Object.freeze(items);
        const view={members:key,tile,items,indices:new Map(items.map((v,i)=>[v,i]))};
        view.saved=JSON.stringify(snapshot(view));
        views.set(key,view);
        return items;
    }
    function sync(model) {
        for (const view of views.values()) {
            if (model && !view.members.has(model.index)) continue;
            const items=snapshot(view);
            if (JSON.stringify(items)===view.saved) continue;
            for (const index of view.members) call("editModel",index,{entities:{tile:view.tile,items}});
            view.indices=new Map(view.items.map((v,i)=>[v,i]));
            view.saved=JSON.stringify(snapshot(view));
        }
    }
    function initialise(model,tile,source) {
        if (source==null) return;
        const items=new ArrayList(source);
        if (items.isEmpty()) return;
        const members=group(model,tile);
        views.set(members,{members,tile,items,indices:new Map()});
        sync(model);
    }
    return {classes,get,sync,cloned,initialise,encode};
};
