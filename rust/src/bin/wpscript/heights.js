// SPDX-License-Identifier: GPL-3.0-or-later
// The script owns mutable child relationships. Recompile only nodes whose
// settings or children changed, and give MappingOp the native root handle.
globalThis.__heightMaps = function(call,NoiseSettings,File) {
    class Rectangle {
        constructor(x,y,width,height) {
            if (x instanceof Rectangle) ({x,y,width,height} = x);
            Object.assign(this,{x:x|0,y:y|0,width:width|0,height:height|0});
        }
        getX() { return this.x; }
        getY() { return this.y; }
        getWidth() { return this.width; }
        getHeight() { return this.height; }
        getMinX() { return this.x; }
        getMinY() { return this.y; }
        getMaxX() { return this.x+this.width; }
        getMaxY() { return this.y+this.height; }
        contains(x,y) {
            if (typeof x === "object") ({x,y} = x);
            return x >= this.x && y >= this.y && x < this.getMaxX() && y < this.getMaxY();
        }
        isEmpty() { return this.width <= 0 || this.height <= 0; }
    }
    // Handles are immutable. A mutation makes the next lookup re-check
    // child handles, including when several maps share the same child.
    let generation = 0;
    class AbstractHeightMap {
        constructor(name,node) {
            this.name = name ?? null;
            this.node = node;
            this.seed = 0n;
            this.parent = null;
        }
        invalidate() { this.lease = null; generation++; }
        nativeId() {
            if (this.lease && this.generation === generation) return this.lease();
            const children = this.children?.map(c => c.nativeId()) ?? [];
            if (!this.lease || children.some((v,i) => v !== this.inputs[i])) {
                this.lease = __lease(call("heightNode",this.node,children),4);
                this.reader = __heightReader(this.lease());
                this.inputs = children;
                this.cachedRange = null;
            }
            this.generation = generation;
            return this.lease();
        }
        getClass() { return this.constructor; }
        getName() { return this.name; }
        setName(name) { this.name = name; }
        getParent() { return this.parent; }
        getSeed() { return this.seed; }
        setSeed(seed) { this.seed = BigInt.asIntN(64,BigInt(seed)); }
        getHeight(x,y) {
            if (x === undefined && this.node.height != null) return this.node.height;
            if (this.generation !== generation) this.nativeId();
            return this.reader(x,y,!Number.isInteger(x) || !Number.isInteger(y));
        }
        ["getHeight(float,float)"](x,y) { this.nativeId(); return this.reader(x,y,true); }
        ["getHeight(int,int)"](x,y) { this.nativeId(); return this.reader(x|0,y|0,false); }
        getColour(x,y) { return call("heightColour",this.nativeId(),x,y); }
        getRange() {
            const id = this.nativeId();
            this.cachedRange ??= call("heightRange",id);
            return this.cachedRange.slice();
        }
        getBaseHeight() { return this.getRange()[0]; }
        isConstant() { return false; }
        getConstantValue() { throw new Error("Not a constant height map"); }
        getExtent() {
            const r = call("heightExtent",this.nativeId());
            return r && new Rectangle(...r);
        }
        clone() {
            return Object.assign(Object.create(Object.getPrototypeOf(this)),this,{node:{...this.node},parent:null});
        }
        plus(other) { return new SumHeightMap(this,asMap(other)); }
        minus(other) { return new DifferenceHeightMap(this,asMap(other)); }
        times(other) { return new ProductHeightMap(this,asMap(other)); }
        smoothed() { return new BicubicHeightMap(this); }
        scaled(scale) { return TransformingHeightMap.build().withHeightMap(this).withScale(scale).now(); }
        clamped(min,max) { return new MaximisingHeightMap(new MinimisingHeightMap(this,asMap(max)),asMap(min)); }
    }
    function asMap(value) { return value instanceof AbstractHeightMap ? value : new ConstantHeightMap(value); }
    class ConstantHeightMap extends AbstractHeightMap {
        constructor(name,height) {
            if (arguments.length === 1) { height = name; name = null; }
            super(name,{kind:"Constant",height:Number(height)});
        }
        isConstant() { return true; }
        getConstantValue() { return this.node.height; }
    }
    class BitmapHeightMap extends AbstractHeightMap {
        constructor(b) {
            super(b.name,{kind:"Bitmap",index:b.index});
            Object.assign(this,b);
        }
        static getDeclaredField(name) {
            if (name !== "image") throw new Error("Unknown field "+name);
            return {setAccessible() {},get:map => map.getImage()};
        }
        getImage() { return this; }
        getRaster() {
            const b = this;
            return {getSamples(x,y,w,h,band,buf) {
                if (band !== 0) throw new Error("Only the height channel is available");
                buf ??= new Int32Array(w*h);
                for (let row = 0; row < h; row++) {
                    const values = __samples(b.index,x,y+row,w);
                    if (!values) throw new RangeError("Invalid sample bounds");
                    buf.set(values,row*w);
                }
                return buf;
            }};
        }
        getWidth() { return this.width; }
        getHeight(x,y) { return x === undefined ? this.height : super.getHeight(x,y); }
        getBitDepth() { return this.bitDepth; }
        getMinHeight() { return this.limits[0]; }
        getMaxHeight() { return this.limits[1]; }
        getChannel() { return this.channel; }
        getImageFile() { return this.file == null ? null : new File(this.file); }
        hasAlpha() { return this.alpha; }
        isSigned() { return this.limits[0] < 0; }
        isFloatingPoint() { return this.floating; }
        isRepeat() { return false; }
    }
    class DelegatingHeightMap extends AbstractHeightMap {
        constructor(name,node,roles,children) {
            super(name,node);
            this.roles = roles;
            this.children = children;
            for (const child of children) child.parent = this;
        }
        getHeightMapCount() { return this.children.length; }
        getRole(i) { return this.roles[i]; }
        getIndex(key) {
            const index = (typeof key === "string" ? this.roles : this.children).indexOf(key);
            if (index < 0) throw new Error("Unknown height map child");
            return index;
        }
        getHeightMap(key) { return this.children[typeof key === "number" ? key : this.getIndex(key)]; }
        setHeightMap() { throw new Error("Height map slot already occupied"); }
        replace(key,value) {
            const i = typeof key === "number" ? key : this.getIndex(key);
            const old = this.children[i];
            if (!old || !(value instanceof AbstractHeightMap)) throw new Error("Invalid child");
            old.parent = null;
            this.children[i] = value;
            value.parent = this;
            this.invalidate();
            return typeof key === "number" ? old : i;
        }
        getSeed() { return this.children[0].getSeed(); }
        setSeed(seed) { for (const c of this.children) c.setSeed(seed); }
        isConstant() { return this.children.every(c => c.isConstant()); }
        getConstantValue() { return this.isConstant() ? this.getHeight(0,0) : 0; }
        recalculateConstantValue() { this.invalidate(); this.nativeId(); }
        clone() {
            const copy = super.clone();
            copy.children = this.children.map(c => c.clone());
            for (const child of copy.children) child.parent = copy;
            return copy;
        }
    }
    class CombiningHeightMap extends DelegatingHeightMap {
        constructor(kind,args) {
            const name = args.length === 3 ? args.shift() : null;
            super(name,{kind},["heightMap1","heightMap2"],args);
        }
        getHeightMap1() { return this.children[0]; }
        getHeightMap2() { return this.children[1]; }
        setHeightMap1(map) { this.replace(0,map); }
        setHeightMap2(map) { this.replace(1,map); }
        clone() { const copy = super.clone(); copy.setSeed(this.getSeed()); return copy; }
    }
    class SumHeightMap extends CombiningHeightMap { constructor(...args) { super("Sum",args); } }
    class DifferenceHeightMap extends CombiningHeightMap { constructor(...args) { super("Difference",args); } }
    class ProductHeightMap extends CombiningHeightMap { constructor(...args) { super("Product",args); } }
    class MaximisingHeightMap extends CombiningHeightMap { constructor(...args) { super("Maximising",args); } }
    class MinimisingHeightMap extends CombiningHeightMap { constructor(...args) { super("Minimising",args); } }
    class BicubicHeightMap extends DelegatingHeightMap {
        constructor(base,repeat=false) {
            super(null,{kind:"Bicubic",repeat:!!repeat},["baseHeightMap"],[base]);
            this.nativeId();
        }
        isRepeat() { return this.node.repeat; }
    }
    class TransformingHeightMapBuilder {
        constructor() { this.withScale(1).withOffset(0,0).withRotation(0); }
        withName(name) { this.name = name; return this; }
        withHeightMap(base) { this.base = base; return this; }
        withScale(x,y=x) { this.scale = [x,y]; return this; }
        withOffset(x,y) { this.offset = [x,y]; return this; }
        withRotation(r) { this.rotation = r; return this; }
        now() { return new TransformingHeightMap(this.name,this.base,...this.scale,...this.offset,this.rotation); }
    }
    class TransformingHeightMap extends DelegatingHeightMap {
        constructor(name,base,sx,sy,x,y,r) {
            super(name,{kind:"Transforming",scale:[sx,sy].map(Math.fround),offset:[x|0,y|0],rotation:Math.fround(r)},
                ["baseHeightMap"],[base]);
        }
        static build() { return new TransformingHeightMapBuilder(); }
        getScaleX() { return this.node.scale[0]; }
        getScaleY() { return this.node.scale[1]; }
        getOffsetX() { return this.node.offset[0]; }
        getOffsetY() { return this.node.offset[1]; }
        getRotation() { return this.node.rotation; }
    }
    class NoiseHeightMap extends AbstractHeightMap {
        constructor(...args) {
            const name = args[0] == null || typeof args[0] === "string" ? args.shift() : null;
            if (args[0] instanceof NoiseSettings) {
                const settings = args.shift();
                args.unshift(settings.getRange()*2, Math.fround(settings.getScale()/5),settings.getRoughness()+1);
            }
            const [height,scale,octaves,offset] = args;
            if (octaves > 10) throw new Error("More than 10 octaves not supported");
            const seed = BigInt.asIntN(64,BigInt(offset ?? call("randomSeed")));
            super(name,{kind:"Noise",height:Number(height),scale:Number(scale),octaves:octaves|0,seed:String(seed)});
            this.seedOffset = seed;
        }
        getScale() { return this.node.scale; }
        getOctaves() { return this.node.octaves; }
        getSeedOffset() { return this.seedOffset; }
        setSeed(seed) {
            super.setSeed(seed);
            const key = String(BigInt.asIntN(64,this.seed+this.seedOffset));
            if (key !== this.node.seed) { this.node.seed = key; this.invalidate(); }
        }
        getValue(...coords) { return call("noiseValue",this.nativeId(),coords); }
    }
    class BandedHeightMap extends AbstractHeightMap {
        constructor(...args) {
            const name = args.length === 6 ? args.shift() : null;
            const [left,a,right,b,smooth] = args;
            super(name,{kind:"Banded",lengths:[left|0,right|0],ends:[Number(a),Number(b)],smooth:!!smooth});
        }
        getSegment1Length() { return this.node.lengths[0]; }
        getSegment2Length() { return this.node.lengths[1]; }
        getSegment1EndHeight() { return this.node.ends[0]; }
        getSegment2EndHeight() { return this.node.ends[1]; }
        isSmooth() { return this.node.smooth; }
    }
    class MandelbrotHeightMap extends AbstractHeightMap {
        constructor() { super(null,{kind:"Mandelbrot"}); }
    }
    class NinePatchHeightMap extends AbstractHeightMap {
        constructor(...args) {
            const name = args[0] == null || typeof args[0] === "string" ? args.shift() : null;
            if (args.length === 3) args.unshift(0);
            const [inner,border,coast,height] = args;
            if (inner<0 || border<0 || coast<0 || height<=0 || !(inner || border || coast)) throw new Error("Invalid patch size");
            super(name,{kind:"NinePatch",inner:inner|0,border:border|0,coast:coast|0,height:Number(height)});
        }
        getInnerSizeX() { return this.node.inner; }
        getInnerSizeY() { return this.node.inner; }
        getBorderSize() { return this.node.border; }
        getCoastSize() { return this.node.coast; }
    }
    class ShelvingHeightMap extends DelegatingHeightMap {
        constructor(base) { super(null,{kind:"Shelving",period:32,strength:8},["baseHeightMap"],[base]); }
        getShelveHeight() { return this.node.period; }
        setShelveHeight(h) { this.node.period = h|0; this.invalidate(); }
        getShelveStrength() { return this.node.strength; }
        setShelveStrength(n) { this.node.strength = n|0; this.invalidate(); }
        getRange() { return super.getRange().slice(0,1); }
    }
    class SlopeHeightMap extends DelegatingHeightMap {
        constructor(base,vertical=1,name) {
            if (typeof vertical === "string" || vertical == null) { name = vertical; vertical = 1; }
            if (name === undefined && base.getName() != null) name = "Slope of "+base.getName();
            super(name,{kind:"Slope",vertical:Math.fround(vertical)},["baseHeightMap"],[base]);
        }
        getVerticalScaling() { return this.node.vertical; }
        setVerticalScaling(n) { this.node.vertical = Math.fround(n); this.invalidate(); }
        clone() { return new SlopeHeightMap(this.children[0].clone(),this.name); }
    }
    class DisplacementHeightMap extends DelegatingHeightMap {
        constructor(...args) {
            const name = args.length === 4 ? args.shift() : null;
            super(name,{kind:"Displacement"},["baseHeightMap","angleMap","distanceMap"],args);
        }
        getAngleMap() { return this.children[1]; }
        getDistanceMap() { return this.children[2]; }
        setAngleMap(map) { this.replace(1,map); }
        setDistanceMap(map) { this.replace(2,map); }
        clone() { const copy = super.clone(); copy.setSeed(this.getSeed()); return copy; }
    }
    for (const type of [SlopeHeightMap,DisplacementHeightMap,TransformingHeightMap]) {
        type.prototype.getBaseHeightMap = function() { return this.children[0]; };
        type.prototype.setBaseHeightMap = function(map) { this.replace(0,map); };
    }
    function register(types) {
        types.set("java.awt.Rectangle",Rectangle);
        types.set("org.pepsoft.worldpainter.HeightMap",AbstractHeightMap);
        const prefix = "org.pepsoft.worldpainter.heightMaps.";
        for (const type of [AbstractHeightMap,ConstantHeightMap,BitmapHeightMap,DelegatingHeightMap,
            CombiningHeightMap,SumHeightMap,DifferenceHeightMap,ProductHeightMap,MaximisingHeightMap,
            MinimisingHeightMap,BicubicHeightMap,TransformingHeightMap,NoiseHeightMap,BandedHeightMap,
            MandelbrotHeightMap,NinePatchHeightMap,ShelvingHeightMap,SlopeHeightMap,DisplacementHeightMap]) {
            types.set(prefix+type.name,type);
        }
        types.set(prefix+"TransformingHeightMap$TransformingHeightMapBuilder",TransformingHeightMapBuilder);
    }
    return {register,BitmapHeightMap};
};
