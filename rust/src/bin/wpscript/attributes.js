// SPDX-License-Identifier: GPL-3.0-or-later
// AttributeKey and the Java collection values exposed by World2 and Dimension.
globalThis.__attributeBindings=function() {
    function hash(text) {
        let n=0;
        for (let i=0;i<text.length;i++) n=(Math.imul(31,n)+text.charCodeAt(i))|0;
        return n;
    }
    function integer(text,bits) {
        if (!/^[+-]?[0-9]+$/.test(String(text))) throw new Error("NumberFormatException");
        const n=BigInt(text);
        if (BigInt.asIntN(bits,n)!==n) throw new Error("NumberFormatException");
        return bits===32 ? Number(n) : n;
    }
    class AttributeKey {
        constructor(key,defaultValue=null) {
            if (key==null) throw new TypeError("key");
            Object.defineProperties(this,{key:{value:String(key),enumerable:true},defaultValue:{value:defaultValue,enumerable:true}});
        }
        getClass() { return this.constructor; }
        get(attributes) {
            if (attributes==null) return this.defaultValue;
            const has=attributes.containsKey ? attributes.containsKey(this.key) : attributes.has(this.key);
            return has ? attributes.get(this.key) : this.defaultValue;
        }
        getFromString(attributes) {
            if (attributes==null || !(attributes.containsKey ? attributes.containsKey(this.key) : attributes.has(this.key)))
                return this.defaultValue;
            return this.toValue(attributes.get(this.key));
        }
        toString(value) {
            if (!arguments.length) return this.key;
            if (value==null) throw new TypeError("null attribute");
            return String(value);
        }
        toValue() { throw new Error("UnsupportedOperationException"); }
        equals(other) { return other instanceof AttributeKey && other.key===this.key; }
        hashCode() { return hash(this.key); }
    }
    class IntegerAttributeKey extends AttributeKey {
        constructor(name,value) { super(name,value==null ? null : integer(value,32)); }
        toValue(text) { return integer(text,32); }
    }
    class LongAttributeKey extends AttributeKey {
        constructor(name,value) { super(name,value==null ? null : integer(value,64)); }
        toValue(text) { return integer(text,64); }
    }
    class StringAttributeKey extends AttributeKey {
        toValue(text) { return text; }
    }
    const invoke=(fn,name,...args)=>typeof fn==="function" ? fn(...args) : fn[name](...args);
    class Optional {
        constructor(value) { this.value=value ?? null; Object.freeze(this); }
        static empty() { return empty; }
        static of(value) {
            if (value==null) throw new TypeError("null");
            return new Optional(value);
        }
        static ofNullable(value) { return value==null ? empty : new Optional(value); }
        getClass() { return Optional; }
        get() { return this.orElseThrow(); }
        isPresent() { return this.value!==null; }
        isEmpty() { return this.value===null; }
        ifPresent(fn) { if (this.isPresent()) invoke(fn,"accept",this.value); }
        ifPresentOrElse(fn,otherwise) { if (this.isPresent()) this.ifPresent(fn); else invoke(otherwise,"run"); }
        filter(predicate) { return this.isEmpty() || invoke(predicate,"test",this.value) ? this : empty; }
        map(fn) { return this.isEmpty() ? empty : Optional.ofNullable(invoke(fn,"apply",this.value)); }
        flatMap(fn) {
            const result=this.isEmpty() ? empty : invoke(fn,"apply",this.value);
            if (!(result instanceof Optional)) throw new TypeError("Expected Optional");
            return result;
        }
        or(fn) {
            if (this.isPresent()) return this;
            const result=invoke(fn,"get");
            if (!(result instanceof Optional)) throw new TypeError("Expected Optional");
            return result;
        }
        orElse(fallback) { return this.value ?? fallback; }
        orElseGet(fn) { return this.value ?? invoke(fn,"get"); }
        orElseThrow(fn) {
            if (this.isPresent()) return this.value;
            throw arguments.length ? invoke(fn,"get") : new Error("NoSuchElementException: No value present");
        }
        equals(other) { return other instanceof Optional && equal(this.value,other.value); }
        toString() { return this.isEmpty() ? "Optional.empty" : "Optional["+this.value+"]"; }
    }
    const empty=new Optional(null);
    const primitive={B:[Int8Array,"Int8"],S:[Int16Array,"Int16"],I:[Int32Array,"Int32"],
        J:[BigInt64Array,"BigInt64"],F:[Float32Array,"Float32"],D:[Float64Array,"Float64"]};
    let equal,ArrayList,HashSet,HashMap,Point,File,UUID,JavaFloat;
    function register(types,classes) {
        ({equal,ArrayList,HashSet,HashMap,Point,File,JavaFloat}=classes);
        UUID=types.get("java.util.UUID");
        for (const [name,cls] of Object.entries({AttributeKey,IntegerAttributeKey,LongAttributeKey,StringAttributeKey}))
            types.set("org.pepsoft.util."+name,cls);
        types.set("java.util.Optional",Optional);
    }

    // One-based references preserve aliases and cycles within an attribute.
    // Java primitive arrays use big-endian bytes even on little-endian hosts.
    function encode(value) {
        const seen=new Map(), values=[], items=[];
        function ref(v) {
            if (v==null) return 0;
            if (seen.has(v)) return seen.get(v);
            const id=values.push(v);
            if (typeof v==="object") seen.set(v,id);
            return id;
        }
        function row(v) {
            if (typeof v==="string") return ["Text",v];
            if (typeof v==="boolean") return ["Boolean",v];
            if (typeof v==="bigint") return ["Long",String(v)];
            if (v instanceof JavaFloat) return ["Single",String(v)];
            if (typeof v==="number") return (v|0)===v && !Object.is(v,-0) ? ["Integer",v] : ["Double",Object.is(v,-0) ? "-0" : String(v)];
            if (v instanceof Point) return ["Point",[v.x|0,v.y|0]];
            if (v instanceof File) return ["File",v.getPath()];
            if (v instanceof UUID) return ["UUID",v.toString()];
            if (v instanceof Map) return ["Map",Array.from(v,([k,item])=>[ref(k),ref(item)])];
            if (v instanceof HashSet || v instanceof Set) return ["Set",Array.from(v,ref)];
            if (Array.isArray(v)) return [v instanceof ArrayList ? "List" : "Array",Array.from(v,ref)];
            if (ArrayBuffer.isView(v)) {
                for (const [code,[type,method]] of Object.entries(primitive)) if (v instanceof type) {
                    const bytes=new Uint8Array(v.byteLength), data=new DataView(bytes.buffer);
                    for (let i=0;i<v.length;i++) data["set"+method](i*type.BYTES_PER_ELEMENT,v[i]);
                    return ["Primitive",[code,Array.from(bytes)]];
                }
            }
            throw new TypeError("Unsupported WorldPainter attribute value");
        }
        ref(value);
        for (const v of values) {
            const [kind,value]=row(v);
            items.push({kind,value});
        }
        return items;
    }
    function decode(items) {
        const values=[null];
        for (const {kind,value:v} of items) {
            switch (kind) {
                case "Map": values.push(new HashMap()); break;
                case "Set": values.push(new HashSet()); break;
                case "List": values.push(new ArrayList()); break;
                case "Array": values.push([]); break;
                case "UUID": values.push(UUID.fromString(v)); break;
                case "File": values.push(new File(v)); break;
                case "Point": values.push(new Point(...v)); break;
                case "Long": values.push(BigInt(v)); break;
                case "Double": case "Single": values.push(v==="inf" ? Infinity : v==="-inf" ? -Infinity : Number(v)); break;
                case "Primitive": {
                    const [code,bytes]=v, [type,method]=primitive[code];
                    const data=new DataView(Uint8Array.from(bytes).buffer);
                    const array=new type(bytes.length/type.BYTES_PER_ELEMENT);
                    for (let i=0;i<array.length;i++) array[i]=data["get"+method](i*type.BYTES_PER_ELEMENT);
                    values.push(array);
                    break;
                }
                default: values.push(v);
            }
        }
        items.forEach(({kind,value},i)=>{
            const target=values[i+1];
            if (kind==="Map") for (const [key,item] of value) target.set(values[key],values[item]);
            else if (kind==="Set") for (const id of value) target.add(values[id]);
            else if (kind==="Array" || kind==="List") for (const id of value) target.push(values[id]);
        });
        return values[1] ?? null;
    }
    const holders=new WeakMap(), caches=new WeakMap();
    function bind(target,access,changed,world=false) {
        const cache=new Map();
        caches.set(target,cache);
        function remember(name,value,managed) {
            const snapshot=typeof value==="object" && value!=null ? JSON.stringify(encode(value)) : null;
            cache.set(name,{value,managed,snapshot});
        }
        target.getAttribute=key=>{
            if (!(key instanceof AttributeKey)) throw new TypeError("Expected AttributeKey");
            if (!cache.has(key.key)) {
                const result=access(key.key,null);
                if (result) remember(key.key,decode(result.items),result.managed);
            }
            const value=cache.has(key.key) ? cache.get(key.key).value : key.defaultValue;
            return world ? Optional.ofNullable(value) : value;
        };
        target.setAttribute=(key,value,managed=false)=>{
            if (!(key instanceof AttributeKey)) throw new TypeError("Expected AttributeKey");
            if (world && managed) throw new TypeError("World2 does not support managed attributes");
            if (key instanceof LongAttributeKey && value!=null) value=integer(value,64);
            const remove=!managed && equal(value,key.defaultValue);
            access(key.key,{managed:!!managed,remove,items:remove ? [] : encode(value)});
            if (remove) cache.delete(key.key);
            else remember(key.key,value ?? null,!!managed);
            changed();
        };
        holders.set(target,()=>{
            for (const [name,entry] of cache) if (entry.snapshot!==null) {
                const items=encode(entry.value), next=JSON.stringify(items);
                if (next!==entry.snapshot) {
                    access(name,{managed:entry.managed,items});
                    entry.snapshot=next;
                }
            }
        });
    }
    function invalidateManaged(target) {
        const cache=caches.get(target);
        for (const [key,entry] of cache) if (entry.managed) cache.delete(key);
    }
    return {AttributeKey,bind,register,encode,decode,invalidateManaged,flush:target=>holders.get(target)?.()};
};
