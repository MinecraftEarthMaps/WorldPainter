// SPDX-License-Identifier: GPL-3.0-or-later
// Script views of BufferedImage colour components and Raster sample sizes.
// Indexed images have one raster band even when their palette includes alpha.
globalThis.__colorModels=function() {
    const DataBuffer={TYPE_BYTE:0,TYPE_USHORT:1,TYPE_SHORT:2,TYPE_INT:3,TYPE_FLOAT:4,TYPE_DOUBLE:5,TYPE_UNDEFINED:32,
        getDataTypeSize(type) {
            if (type<0 || type>5) throw new Error("Unknown data type");
            return [8,16,16,32,32,64][type];
        }};
    const Transparency={OPAQUE:1,BITMASK:2,TRANSLUCENT:3};
    function sizes(n,bits,band) {
        if (band==null) return new Int32Array(n).fill(bits);
        if (band<0 || band>=n) throw new RangeError("Invalid component");
        return bits;
    }
    class SampleModel {
        constructor(image) {
            const b=image.snapshot();
            this.width=b.width;
            this.height=b.height;
            this.bands=b.bands;
            this.bits=b.bitDepth;
            this.type=[1,2,4].includes(image.getType())?3:
                b.floating?(this.bits===64?5:4):this.bits<=8?0:this.bits===16?(b.limits[0]<0?2:1):3;
        }
        getWidth() { return this.width; }
        getHeight() { return this.height; }
        getNumBands() { return this.bands; }
        getSampleSize(band) { return sizes(this.bands,this.bits,band); }
        getDataType() { return this.type; }
        getTransferType() { return this.type; }
    }
    class ColorModel {
        constructor(bits,colors,alpha,transfer) {
            Object.assign(this,{bits,colors,alpha,transfer});
        }
        getClass() { return this.constructor; }
        hasAlpha() { return this.alpha; }
        isAlphaPremultiplied() { return false; }
        getTransparency() { return this.alpha?3:1; }
        getTransferType() { return this.transfer; }
        getNumColorComponents() { return this.colors; }
        getNumComponents() { return this.colors+Number(this.alpha); }
        getPixelSize() { return this.bits*this.getNumComponents(); }
        getComponentSize(i) { return sizes(this.getNumComponents(),this.bits,i); }
    }
    class IndexColorModel extends ColorModel {
        constructor(bits,size,red,green,blue,alpha,transfer=bits>8?1:0) {
            if (bits<1 || bits>16 || size<1 || size>65536 || (transfer!==0 && transfer!==1))
                throw new Error("IllegalArgumentException: invalid index colour model");
            const interleaved=typeof green==="number",packed=interleaved && arguments.length===7;
            const read=(data,i)=>{
                if (data==null || i<0 || i>=data.length) throw new RangeError("Incomplete palette");
                return data[i]&255;
            };
            const values=[];
            let transparent=-1,partial=false;
            for (let i=0;i<size;i++) {
                let r,g,b,a=255;
                if (packed) {
                    if (green<0 || green+i>=red.length) throw new RangeError("Incomplete palette");
                    const rgb=red[green+i];
                    r=rgb>>>16&255; g=rgb>>>8&255; b=rgb&255;
                    if (blue) a=rgb>>>24;
                } else if (interleaved) {
                    const base=green+i*(blue?4:3);
                    r=read(red,base); g=read(red,base+1); b=read(red,base+2);
                    if (blue) a=read(red,base+3);
                } else {
                    r=read(red,i); g=read(green,i); b=read(blue,i);
                    if (alpha!=null && typeof alpha!=="number") a=read(alpha,i);
                }
                if (alpha===i) a=0;
                if (!a && (transparent<0 || alpha===i)) transparent=i;
                if (a!==0 && a!==255) partial=true;
                values.push((a<<24|r<<16|g<<8|b)>>>0);
            }
            super(8,3,partial || transparent>=0,transfer);
            this.palette=Object.freeze(values);
            this.depth=bits;
            this.transparent=transparent;
            this.partial=partial;
        }
        getTransparency() { return this.partial?3:this.alpha?2:1; }
        getPixelSize() { return this.depth; }
        getTransparentPixel() { return this.transparent; }
        getMapSize() { return this.palette.length; }
        getRGB(i) {
            const bits=this.depth===3?4:this.depth>4 && this.depth<8?8:this.depth;
            return this.palette[i&((1<<bits)-1)]|0;
        }
        getRed(i) { return this.getRGB(i)>>>16&255; }
        getGreen(i) { return this.getRGB(i)>>>8&255; }
        getBlue(i) { return this.getRGB(i)&255; }
        getAlpha(i) { return this.getRGB(i)>>>24; }
    }
    for (const part of ["Red","Green","Blue","Alpha","RGB"]) {
        IndexColorModel.prototype["get"+part+"s"]=function(buf) {
            if (buf.length<this.palette.length) throw new RangeError("Palette buffer too small");
            for (let i=0;i<this.palette.length;i++) buf[i]=this["get"+part](i);
        };
    }
    function model(image) {
        const b=image.snapshot();
        if (b.palette) return new IndexColorModel(b.bitDepth,b.palette.length,b.palette,0,b.alpha,-1,0);
        if (b.bitDepth<8) {
            const count=1<<b.bitDepth;
            const gray=Uint8Array.from({length:count},(_,i)=>i*255/(count-1));
            return new IndexColorModel(b.bitDepth,count,gray,gray,gray);
        }
        return new ColorModel(b.bitDepth,b.bands-Number(b.alpha),b.alpha,image.getSampleModel().getTransferType());
    }
    return {model,IndexColorModel,SampleModel,register(types) {
        for (const [name,type] of Object.entries({DataBuffer,ColorModel,IndexColorModel,SampleModel}))
            types.set("java.awt.image."+name,type);
        types.set("java.awt.Transparency",Transparency);
    }};
};
