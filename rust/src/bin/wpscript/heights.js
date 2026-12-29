// SPDX-License-Identifier: GPL-3.0-or-later
// The script owns mutable child relationships. Recompile only nodes whose
// settings or children changed, and give MappingOp the native root handle.
globalThis.__heightMaps = function(call,NoiseSettings,File,BufferedImage) {
    class Rectangle {
        constructor(x,y,width,height) {
            if (x instanceof Rectangle) ({x,y,width,height} = x);
            Object.assign(this,{x:x|0,y:y|0,width:width|0,height:height|0});
        }
        setBounds(x,y,width,height) {
            if (x instanceof Rectangle) ({x,y,width,height}=x);
            Object.assign(this,{x:x|0,y:y|0,width:width|0,height:height|0});
        }
        clone() { return new Rectangle(this); }
        union(other) {
            if (this.width<0 || this.height<0) return new Rectangle(other);
            if (other.width<0 || other.height<0) return this.clone();
            const x=Math.min(this.x,other.x), y=Math.min(this.y,other.y);
            const width=Math.max(this.getMaxX(),other.getMaxX())-x;
            const height=Math.max(this.getMaxY(),other.getMaxY())-y;
            return new Rectangle(x,y,Math.min(width,2147483647),Math.min(height,2147483647));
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
            if (node == null && name != null && typeof name === "object") {
                this.name = null;
                Object.assign(this,name);
            }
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
            if (this.node == null) {
                return Number.isInteger(x) && Number.isInteger(y)
                    ? this["getHeight(int,int)"](x,y) : this["getHeight(float,float)"](x,y);
            }
            if (x === undefined && this.node.height != null) return this.node.height;
            if (this.generation !== generation) this.nativeId();
            return this.reader(x,y,!Number.isInteger(x) || !Number.isInteger(y));
        }
        ["getHeight(float,float)"](x,y) {
            if (this.node != null) { this.nativeId(); return this.reader(x,y,true); }
            x=Math.fround(x); y=Math.fround(y);
            if (this.getHeight !== AbstractHeightMap.prototype.getHeight) return this.getHeight(x,y);
            const ints=this["getHeight(int,int)"];
            if (ints === AbstractHeightMap.prototype["getHeight(int,int)"]) throw new TypeError("Missing HeightMap.getHeight");
            const round=n=>Math.max(-2147483648,Math.min(2147483647,Math.round(n)))|0;
            return ints.call(this,round(x),round(y));
        }
        ["getHeight(int,int)"](x,y) {
            if (this.node != null) { this.nativeId(); return this.reader(x|0,y|0,false); }
            if (this.getHeight !== AbstractHeightMap.prototype.getHeight) return this.getHeight(x|0,y|0);
            return this["getHeight(float,float)"](Math.fround(x|0),Math.fround(y|0));
        }
        getColour(x,y) {
            if (this.node != null) return call("heightColour",this.nativeId(),x,y);
            return (Math.min(255,Math.max(0,Math.round(this["getHeight(int,int)"](x,y))))|0)*0x010101;
        }
        getRange() {
            const id = this.nativeId();
            this.cachedRange ??= call("heightRange",id);
            return this.cachedRange.slice();
        }
        getBaseHeight() { return this.getRange()[0]; }
        isConstant() { return false; }
        getConstantValue() { throw new Error("Not a constant height map"); }
        getExtent() {
            if (this.node == null) return null;
            const r = call("heightExtent",this.nativeId());
            return r && new Rectangle(...r);
        }
        clone() {
            return Object.assign(Object.create(Object.getPrototypeOf(this)),this,{node:this.node && {...this.node},parent:null});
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
    class TileCacheHeightMap extends AbstractHeightMap {
        constructor(index) {
            super(null,{});
            this.reload(index);
        }
        reload(index) {
            this.cachedRange=null;
            this.lease=__lease(index,4);
            this.reader=__heightReader(index);
            this.generation=generation;
        }
        getIcon() { return null; }
    }
    function tileCache(data) {
        return data.index==null ? new ConstantHeightMap(data.constant) : new TileCacheHeightMap(data.index);
    }
    class BitmapHeightMapBuilder {
        constructor() { this.channel = 0; this.repeat = false; }
        withName(name) { this.name = name; return this; }
        withChannel(channel) { this.channel = channel|0; return this; }
        withImage(image) { this.image = image; return this; }
        withFile(file) { this.file = file == null ? null : String(file); return this; }
        withRepeat(value) { this.repeat = !!value; return this; }
        now() {
            if (!this.image) throw new TypeError("Missing bitmap image");
            return new BitmapHeightMap(this.image,this.name,this.channel,this.file,this.repeat);
        }
    }
    class BitmapHeightMap extends AbstractHeightMap {
        constructor(image,name,channel,file,repeat) {
            super(name,{kind:"Bitmap",channel,repeat});
            this.image = image;
            this.file = file;
        }
        static fromFile(b,channel=0) {
            return new BitmapHeightMap(BufferedImage.fromBitmap(b),b.name,channel,b.file,false);
        }
        static build() { return new BitmapHeightMapBuilder(); }
        static getDeclaredField(name) {
            if (name !== "image") throw new Error("Unknown field "+name);
            return {setAccessible() {},get:map => map.getImage()};
        }
        nativeId() {
            const b = this.image.snapshot();
            if (b.index !== this.node.index || this.revision !== b.revision) {
                this.revision = b.revision;
                this.lease = null;
                this.node.index = b.index;
            }
            return super.nativeId();
        }
        getImage() { return this.image; }
        getRaster() { return this.image.getRaster(); }
        getWidth() { return this.image.getWidth(); }
        getHeight(x,y) { return x === undefined ? this.image.getHeight() : super.getHeight(x,y); }
        getBitDepth() { return this.image.snapshot().bitDepth; }
        getMinHeight() { return this.image.snapshot().limits[0]; }
        getMaxHeight() { return this.image.snapshot().limits[1]; }
        getChannel() { return this.node.channel; }
        getImageFile() { return this.file == null ? null : new File(this.file); }
        hasAlpha() { return this.image.snapshot().alpha; }
        isSigned() { return this.getMinHeight() < 0; }
        isFloatingPoint() { return this.image.snapshot().floating; }
        isRepeat() { return this.node.repeat; }
    }
    const scriptBicubic=__scriptBicubic;
    delete globalThis.__scriptBicubic;
    const ints="getHeight(int,int)", floats="getHeight(float,float)";
    // Only mixed trees cross the script boundary. A replacement anywhere in a
    // shared tree invalidates this decision along with the compiled handles.
    function nativeTree(map) {
        if (!(map instanceof DelegatingHeightMap)) return map.node!=null;
        if (map.treeGeneration!==generation) {
            map.nativeChildren=map.children.every(nativeTree);
            map.treeGeneration=generation;
        }
        return map.nativeChildren;
    }
    class DelegatingHeightMap extends AbstractHeightMap {
        constructor(name,node,roles,children) {
            super(name,node);
            this.roles = roles;
            this.children = children;
            for (const child of children) child.parent = this;
            if (node.kind!=="Bicubic") this.determineConstant();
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
            this.determineConstant();
            return typeof key === "number" ? old : i;
        }
        getSeed() { return this.children[0].getSeed(); }
        setSeed(seed) { for (const c of this.children) c.setSeed(seed); }
        isConstant() { return nativeTree(this) ? this.children.every(c=>c.isConstant()) : !!this.constantSample; }
        getConstantValue() { return this.isConstant() ? this.getHeight(0,0) : 0; }
        determineConstant() {
            this.constantSample=null;
            if (!nativeTree(this) && this.children.every(c=>c.isConstant())) {
                this.constantSample={height:this[ints](0,0),colour:this.getColour(0,0)};
            }
        }
        recalculateConstantValue() {
            for (const child of this.children) {
                if (child instanceof DelegatingHeightMap) child.recalculateConstantValue();
            }
            this.invalidate();
            this.determineConstant();
            if (nativeTree(this)) this.nativeId();
        }
        getHeight(x,y) {
            if (nativeTree(this)) return super.getHeight(x,y);
            return Number.isInteger(x) && Number.isInteger(y) ? this[ints](x,y) : this[floats](x,y);
        }
        [ints](x,y) {
            if (this.constantSample) return this.constantSample.height;
            return nativeTree(this) ? super[ints](x,y) : this.sampleChild(x|0,y|0,ints);
        }
        [floats](x,y) {
            if (this.constantSample) return this.constantSample.height;
            return nativeTree(this) ? super[floats](x,y) : this.sampleChild(Math.fround(x),Math.fround(y),floats);
        }
        getColour(x,y) {
            if (this.constantSample) return this.constantSample.colour;
            if (nativeTree(this)) return super.getColour(x,y);
            return (Math.min(255,Math.max(0,Math.round(this[ints](x,y))))|0)*0x010101;
        }
        getExtent() {
            if (nativeTree(this)) return super.getExtent();
            return this.node.kind==="Shelving" ? null : this.children[0].getExtent();
        }
        getRange() {
            if (nativeTree(this)) return super.getRange();
            return this.node.kind==="Slope" ? [0,90] : this.children[0].getRange();
        }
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
        combine(a,b) {
            switch (this.node.kind) {
                case "Sum": return a+b;
                case "Difference": return a-b;
                case "Product": return a*b;
                case "Maximising": return Math.max(a,b);
                case "Minimising": return Math.min(a,b);
            }
        }
        sampleChild(x,y,method) {
            const a=Number(this.children[0][method](x,y));
            if (this.node.kind==="Product" && a===0) return 0;
            return this.combine(a,Number(this.children[1][method](x,y)));
        }
        getRange() {
            if (nativeTree(this)) return super.getRange();
            const a=this.children[0].getRange(), b=this.children[1].getRange();
            return [this.combine(a[0],b[0]),this.combine(a[1],b[1])];
        }
        getExtent() {
            if (nativeTree(this)) return super.getExtent();
            const a=this.children[0].getExtent(), b=this.children[1].getExtent();
            return a && b ? a.union(b) : a ?? b;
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
            if (nativeTree(this)) this.nativeId();
            else {
                this.captureExtent();
                this.determineConstant();
            }
        }
        captureExtent() {
            const r=this.children[0].getExtent();
            if (r && (r.x!==0 || r.y!==0)) throw new Error("Only extents with the origin at zero are currently supported");
            if (this.node.repeat && (!r || r.width<=0 || r.height<=0))
                throw new Error("Base height map must have an extent if it is to be repeated");
            this.extent=r;
            this.width=r?.width ?? -1;
            this.height=r?.height ?? -1;
        }
        getExtent() {
            if (nativeTree(this)) return super.getExtent();
            if (this.width===undefined) this.captureExtent();
            return this.extent;
        }
        sampleChild(x,y,method) {
            if (this.width===undefined) this.captureExtent();
            const base=this.children[0];
            if (method===ints) {
                const mod=(v,n)=>((v%n)+n)%n;
                return this.node.repeat ? base[ints](mod(x,this.width),mod(y,this.height)) : base[ints](x,y);
            }
            return scriptBicubic(x,y,this.width,this.height,this.node.repeat,(u,v)=>Number(base[floats](u,v)));
        }
        isRepeat() { return this.node.repeat; }
    }
    class TransformingHeightMapBuilder {
        constructor() { this.withScale(1).withOffset(0,0).withRotation(0); }
        withName(name) { this.name = name; return this; }
        withHeightMap(base) { this.base = base; return this; }
        withScale(x,y) {
            this.scale = arguments.length===1 ? [Math.fround(x),Math.fround(x)] : [x|0,y|0];
            return this;
        }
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
        translateOnly() {
            const {scale,rotation}=this.node;
            return scale[0]===1 && scale[1]===1 && rotation===0;
        }
        transform(x,y) {
            this.matrix ??= call("heightTransform",this.node);
            return this.matrix.map(([a,b,c])=>Math.fround(a*Math.fround(x)+b*Math.fround(y)+c));
        }
        sampleChild(x,y,method) {
            const base=this.children[0];
            if (!this.translateOnly()) return base[floats](...this.transform(x,y));
            const [dx,dy]=this.node.offset;
            return method===ints ? base[ints]((x-dx)|0,(y-dy)|0)
                : base[floats](Math.fround(x-Math.fround(dx)),Math.fround(y-Math.fround(dy)));
        }
        getColour(x,y) {
            if (this.constantSample) return this.constantSample.colour;
            if (nativeTree(this)) return super.getColour(x,y);
            const [dx,dy]=this.node.offset;
            if (this.translateOnly()) return this.children[0].getColour((x-dx)|0,(y-dy)|0);
            const round=n=>Math.max(-2147483648,Math.min(2147483647,Math.round(n)))|0;
            return this.children[0].getColour(...this.transform(x,y).map(round));
        }
        getExtent() {
            if (nativeTree(this)) return super.getExtent();
            const r=this.children[0].getExtent();
            if (!r) return null;
            const [dx,dy]=this.node.offset;
            if (this.translateOnly()) return new Rectangle(r.x+dx,r.y+dy,r.width,r.height);
            return new Rectangle(...call("heightTransform",this.node,[r.x,r.y,r.width,r.height]));
        }
        getScaleX() { return this.node.scale[0]; }
        getScaleY() { return this.node.scale[1]; }
        getOffsetX() { return this.node.offset[0]; }
        getOffsetY() { return this.node.offset[1]; }
        getRotation() { return this.node.rotation; }
    }
    const perlin=__perlin, promillage=__promillage, noiseReader=__noiseReader;
    delete globalThis.__perlin;
    delete globalThis.__promillage;
    delete globalThis.__noiseReader;
    const longSeed=n=>BigInt.asIntN(64,BigInt(n));
    class FastPerlin {
        constructor(seed) { this.sampleResult=perlin(String(longSeed(seed)),true); }
        getClass() { return FastPerlin; }
    }
    class PerlinNoise {
        constructor(seed) { this.setSeed(seed); }
        getClass() { return PerlinNoise; }
        getSeed() { return this.seed; }
        setSeed(seed) {
            const n=longSeed(seed);
            if (n!==this.seed) {
                this.seed=n;
                this.getPerlinNoise=perlin(String(n),false);
            }
        }
        clone() { return Object.assign(Object.create(PerlinNoise.prototype),this); }
        static ["getLevelForPromillage(int)"](value) { return PerlinNoise.getLevelForPromillage(value|0); }
        static ["getLevelForPromillage(float)"](value) { return PerlinNoise.getLevelForPromillage(value); }
        static getLevelForPromillage(value) {
            const n=Math.fround(value);
            if (n<0 || n>1000) throw new Error("IllegalArgumentException");
            return promillage(n);
        }
    }
    class NoiseHeightMap extends AbstractHeightMap {
        constructor(...args) {
            const name = args[0] == null || typeof args[0] === "string" ? args.shift() : null;
            if (args[0] instanceof NoiseSettings) {
                const settings = args.shift();
                args.unshift((settings.getRange()*2)|0, Math.fround(settings.getScale()/5),settings.getRoughness()+1);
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
        invalidate() {
            this.valueLease=this.valueReader=null;
            super.invalidate();
        }
        getValue(x,y,z) {
            if (!this.lease || this.generation!==generation) this.nativeId();
            if (this.valueLease!==this.lease) {
                this.valueLease=this.lease;
                this.valueReader=noiseReader(this.lease());
            }
            switch (arguments.length) {
                case 1: return this.valueReader(x);
                case 2: return this.valueReader(x,y);
                case 3: return this.valueReader(x,y,z);
                default: throw new TypeError("Expected one to three coordinates");
            }
        }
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
        shelve(z) { return z-Math.sin(z*(2*Math.PI)/this.node.period)*this.node.strength; }
        sampleChild(x,y) { return this.shelve(this.children[0][floats](Math.fround(x),Math.fround(y))); }
        getRange() {
            const range=super.getRange();
            return nativeTree(this) ? range.slice(0,1) : [this.shelve(range[1])];
        }
    }
    class SlopeHeightMap extends DelegatingHeightMap {
        constructor(base,vertical=1,name) {
            if (typeof vertical === "string" || vertical == null) { name = vertical; vertical = 1; }
            if (name === undefined && base.getName() != null) name = "Slope of "+base.getName();
            super(name,{kind:"Slope",vertical:Math.fround(vertical)},["baseHeightMap"],[base]);
        }
        sampleChild(x,y) {
            x=Math.fround(x); y=Math.fround(y);
            const read=(u,v)=>this.children[0][floats](Math.fround(u),Math.fround(v))/this.node.vertical;
            const gradient=(dx,dy)=>Math.abs(read(x+dx,y+dy)-read(x-dx,y-dy))/(dx && dy ? Math.sqrt(8) : 2);
            return Math.tan(Math.max(gradient(1,0),gradient(1,1),gradient(0,1),gradient(-1,1)))*(180/Math.PI);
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
        displaced(x,y,method) {
            const angle=this.children[1][method](x,y), distance=this.children[2][method](x,y);
            return [x+Math.sin(angle)*distance,y+Math.cos(angle)*distance];
        }
        sampleChild(x,y) {
            return this.children[0][floats](...this.displaced(Math.fround(x),Math.fround(y),floats).map(Math.fround));
        }
        getColour(x,y) {
            if (this.constantSample) return this.constantSample.colour;
            if (nativeTree(this)) return super.getColour(x,y);
            return this.children[0].getColour(...this.displaced(x|0,y|0,ints).map(n=>Math.round(n)|0));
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
    class HeightTransform {
        constructor(scaleAmount,translateAmount) {
            this.factor=Math.fround(Math.fround(scaleAmount|0)/100);
            this.translation=translateAmount|0;
        }
        static get(scale,translate) {
            return (scale|0)===100 && (translate|0)===0 ? HeightTransform.IDENTITY : new HeightTransform(scale,translate);
        }
        isIdentity() { return this===HeightTransform.IDENTITY; }
        ["transformHeight(float)"](height) {
            const f=Math.fround;
            return this.isIdentity()?f(height):f(f(f(height)*this.factor)+f(this.translation));
        }
        ["transformHeight(int)"](height) {
            if (this.isIdentity()) return height|0;
            return Math.max(-2147483648,Math.min(2147483647,Math.round(this["transformHeight(float)"](height|0))))|0;
        }
        transformHeight(height) {
            return Number.isInteger(height)?this["transformHeight(int)"](height):this["transformHeight(float)"](height);
        }
        transformHeightMap(map) {
            if (this.factor!==1) map=new ProductHeightMap(map.getName(),map,new ConstantHeightMap("scale",this.factor));
            if (this.translation!==0) map=new SumHeightMap(map.getName(),map,new ConstantHeightMap("translate",this.translation));
            return map;
        }
    }
    HeightTransform.IDENTITY=Object.freeze(new HeightTransform(100,0));

    // themes.Filter returns an integer layer level. It is a separate Java
    // interface from operations.Filter, which modifies brush strength.
    class ThemeFilter {}
    ThemeFilter.EVERYWHERE=Object.freeze(Object.assign(new ThemeFilter(),{
        getLevel(x,y,z,input) { return input|0; }
    }));
    class HeightFilter extends ThemeFilter {
        constructor(min,max,start,stop,feather) {
            super();
            min|=0; max|=0; start|=0; stop|=0;
            this.startHeight=start;
            this.stopHeight=stop;
            this.feather=!!feather;
            if (feather) {
                this.start=start>min ? Math.max((start-2)|0,min) : min;
                this.fullStart=start>min ? (start+2)|0 : min;
                this.fullEnd=stop<max-1 ? (stop-2)|0 : max-1;
                this.end=stop<max-1 ? Math.min((stop+2)|0,max-1) : max-1;
            } else {
                this.start=this.fullStart=start;
                this.end=this.fullEnd=stop;
            }
        }
        getStartHeight() { return this.startHeight; }
        getStopHeight() { return this.stopHeight; }
        isFeather() { return this.feather; }
        getLevel(x,y,z,input) {
            z|=0; input|=0;
            if (z<this.start || z>this.end) return 0;
            if (z<this.fullStart)
                return (input-Math.trunc(Math.imul(this.fullStart-z,input)/(this.fullStart-this.start+1)))|0;
            if (z<=this.fullEnd) return input;
            return (input-Math.trunc(Math.imul(z-this.fullEnd,input)/(this.end-this.fullEnd+1)))|0;
        }
    }
    function mapRows(root,extra) {
        const rows=[],ids=new Map(),visiting=new Set();
        function visit(map) {
            if (ids.has(map)) return ids.get(map);
            if (visiting.has(map)) throw new Error("Cyclic height map");
            visiting.add(map);
            const children=map.children?.map(visit) ?? [];
            visiting.delete(map);
            const id=rows.length;
            ids.set(map,id);
            rows.push({node:map.node,name:map.name,seed:String(map.seed),
                offset:map.seedOffset==null?null:String(map.seedOffset),children});
            return id;
        }
        const first=visit(root);
        if (extra) return {rows,root:first,maps:extra.map(m=>m==null?null:visit(m))};
        return rows;
    }
    function restoreMap(rows,all=false) {
        const maps=[];
        const binary={Sum:SumHeightMap,Difference:DifferenceHeightMap,Product:ProductHeightMap,
            Minimising:MinimisingHeightMap,Maximising:MaximisingHeightMap};
        for (const {node:n,name,seed,offset,children} of rows) {
            const c=children.map(i=>maps[i]);
            let map;
            switch(n.kind) {
                case "Constant": map=new ConstantHeightMap(name,n.height); break;
                case "Noise": map=new NoiseHeightMap(name,n.height,n.scale,n.octaves,BigInt(offset??0)); break;
                case "Banded": map=new BandedHeightMap(name,n.lengths[0],n.ends[0],n.lengths[1],n.ends[1],n.smooth); break;
                case "NinePatch": map=new NinePatchHeightMap(name,n.inner,n.border,n.coast,n.height); break;
                case "Bicubic": map=new BicubicHeightMap(c[0],n.repeat); break;
                case "Mandelbrot": map=new MandelbrotHeightMap(); break;
                case "Shelving": map=new ShelvingHeightMap(c[0]); break;
                case "Slope": map=new SlopeHeightMap(c[0],n.vertical,name); break;
                case "Displacement": map=new DisplacementHeightMap(name,...c); break;
                case "Transforming": map=new TransformingHeightMap(name,c[0],...n.scale,...n.offset,n.rotation); break;
                default: map=new binary[n.kind](name,...c);
            }
            Object.assign(map,{name,node:n,seed:BigInt(seed)});
            maps.push(map);
        }
        return all ? maps : maps.at(-1);
    }
    for (const [type,method] of [[FastPerlin,"sampleResult"],[PerlinNoise,"getPerlinNoise"],[NoiseHeightMap,"getValue"]]) {
        for (const signature of ["double","double,double","double,double,double"]) {
            type.prototype[method+"("+signature+")"]=function(...coords) { return this[method](...coords); };
        }
    }
    function register(types) {
        types.set("org.pepsoft.util.FastPerlin",FastPerlin);
        types.set("org.pepsoft.util.PerlinNoise",PerlinNoise);
        types.set("org.pepsoft.worldpainter.HeightTransform",HeightTransform);
        types.set("org.pepsoft.worldpainter.themes.Filter",ThemeFilter);
        types.set("org.pepsoft.worldpainter.themes.HeightFilter",HeightFilter);
        types.set("java.awt.Rectangle",Rectangle);
        types.set("org.pepsoft.worldpainter.HeightMap",AbstractHeightMap);
        const prefix = "org.pepsoft.worldpainter.heightMaps.";
        for (const type of [AbstractHeightMap,ConstantHeightMap,BitmapHeightMap,DelegatingHeightMap,
            CombiningHeightMap,SumHeightMap,DifferenceHeightMap,ProductHeightMap,MaximisingHeightMap,
            MinimisingHeightMap,BicubicHeightMap,TransformingHeightMap,NoiseHeightMap,BandedHeightMap,
            MandelbrotHeightMap,NinePatchHeightMap,ShelvingHeightMap,SlopeHeightMap,DisplacementHeightMap]) {
            types.set(prefix+type.name,type);
        }
        types.set(prefix+"BitmapHeightMap$BitmapHeightMapBuilder",BitmapHeightMapBuilder);
        types.set(prefix+"TransformingHeightMap$TransformingHeightMapBuilder",TransformingHeightMapBuilder);
    }
    return {register,nativeTree,Rectangle,AbstractHeightMap,TransformingHeightMap,mapRows,restoreMap,ConstantHeightMap,NoiseHeightMap,SumHeightMap,ProductHeightMap,MaximisingHeightMap,NinePatchHeightMap,DisplacementHeightMap,BitmapHeightMap,tileCache,HeightTransform,HeightFilter,ThemeFilter,changed() { generation++; }};
};
