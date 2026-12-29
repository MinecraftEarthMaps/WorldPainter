// SPDX-License-Identifier: GPL-3.0-or-later
// Material descriptors are independent of the values stored on a block.
globalThis.__materialBindings=function({call,types,enumType,Material,Direction,Integer,fixedMap}) {
    class JavaBoolean {
        static valueOf(value) { return String(value).toLowerCase()==="true"; }
        static parseBoolean(value) { return this.valueOf(value); }
    }
    Object.assign(JavaBoolean,{TRUE:true,FALSE:false,TYPE:"boolean"});
    class JavaString extends String {
        static valueOf(value) { return String(value); }
    }
    types.set("java.lang.Boolean",JavaBoolean);
    types.set("java.lang.String",JavaString);
    Object.defineProperty(Integer,"class",{value:Integer});
    class Property {
        constructor(name,type) {
            this.name=String(name);
            this.type=type;
        }
        fromString(value) {
            if (this.type===JavaString || this.type===String) return value;
            if (this.type===Integer) {
                const n=Number(value);
                if (!/^[+-]?\d+$/.test(value) || n!==(n|0)) throw new RangeError("Invalid integer "+value);
                return n;
            }
            return this.type.parse ? this.type.parse(value) : this.type.valueOf(value);
        }
        toString() { return this.name; }
    }
    const PropertyType=enumType(["BOOLEAN","INTEGER","ENUM"]);
    class PropertyDescriptor {
        constructor(text) {
            const [name,kind]=text.split(":");
            this.name=name;
            this.minValue=this.maxValue=0;
            this.enumValues=null;
            if (kind==="b") this.type=PropertyType.BOOLEAN;
            else if (kind.startsWith("i[")) {
                this.type=PropertyType.INTEGER;
                [this.minValue,this.maxValue]=kind.slice(2,-1).split("-").map(Number);
            } else if (kind.startsWith("e[")) {
                this.type=PropertyType.ENUM;
                this.enumValues=kind.slice(2,-1).split(";");
            } else throw new Error("Could not parse property descriptor "+text);
        }
    }
    types.set("org.pepsoft.minecraft.Property",Property);
    types.set("org.pepsoft.minecraft.Material$PropertyDescriptor",PropertyDescriptor);
    types.set("org.pepsoft.minecraft.Material$PropertyType",PropertyType);
    Object.assign(Material,{PropertyDescriptor,PropertyType});
    for (const [type,keys] of [
        [JavaBoolean,"snowy north east south west up down waterlogged persistent berries tip"],
        [Integer,"layers level age pickles moisture rotation distance flower_amount segment_amount"],
        [JavaString,"half axis type shape hinge vertical_direction"],[Direction,"facing"]
    ]) for (const key of keys.split(" ")) Material[key.toUpperCase()]=new Property(key,type);
    ["AIR","FLUID","INSUBSTANTIAL","MAN_MADE","RESOURCE","NATURAL_SOLID","UNKNOWN"].forEach(
        (key,id)=>Material["CATEGORY_"+key]=id);

    const cache=new WeakMap(), descriptors=new Map();
    function details(m) {
        let data=cache.get(m);
        if (!data) {
            data=call("materialDetails",m);
            cache.set(m,data);
        }
        return data;
    }
    for (const field of ["air","empty","opacity","transparent","translucent","opaque","receivesLight","terrain",
        "insubstantial","veryInsubstantial","solid","resource","tileEntity","tileEntityId","treeRelated","vegetation",
        "blockLight","lightSource","natural","watery","leafBlock","sustainsLeaves","connectingBlock","hasPropertySnowy",
        "canSupportSnow","category","colour"]) {
        Object.defineProperty(Material.prototype,field,{get(){return details(this)[field];}});
    }
    Object.defineProperties(Material.prototype,{
        index:{get(){return Object.hasOwn(this,"blockType")?(this.blockType<0?-1:(this.blockType<<4)|this.data):details(this).index;}},
        blockType:{get(){return this.index>>4;}},
        data:{get(){return this.index<0?-1:this.index&15;}},
        propertyDescriptors:{get(){
            const text=details(this).descriptors;
            if (!text) return null;
            if (!descriptors.has(text)) {
                const entries=text.split(",").sort().map(s=>new PropertyDescriptor(s));
                descriptors.set(text,fixedMap(...entries.flatMap(d=>[d.name,d])));
            }
            return descriptors.get(text);
        }}
    });
    Object.assign(Material.prototype,{
        hasProperty(key) { return this.propertyDescriptors?.has(String(key)) ?? false; },
        hasProperties(...names) {
            if (names.length===1 && Array.isArray(names[0])) names=names[0];
            return this.propertyDescriptors!=null && names.every(n=>this.hasProperty(n));
        },
        is(property) { return this.properties[property.name]==="true"; },
        containsWater() {
            return this.watery || this.is(Material.WATERLOGGED) ||
                (this.isNamed("minecraft:water") && this.getProperty(Material.LEVEL,0)===0);
        },
        withProperties(...pairs) {
            const values={...this.properties};
            for (let i=0;i<pairs.length;i+=2) values[pairs[i]]=String(pairs[i+1]);
            return Material.get(this.name,values);
        }
    });
};
