// SPDX-License-Identifier: GPL-3.0-or-later
// Java stream overloads on the object loaders. File-backed streams keep a
// native buffered reader so decoding starts at the current file position.
globalThis.__inputBindings=function(call,File,Files) {
    function check(bytes,off,len) {
        if (!(bytes instanceof Int8Array || bytes instanceof Uint8Array)) throw new TypeError("Expected byte[]");
        if (!Number.isInteger(off) || !Number.isInteger(len) || off<0 || len<0 || off+len>bytes.length)
            throw new RangeError("IndexOutOfBoundsException");
    }
    class InputStream {
        getClass() { return this.constructor; }
        read(bytes,off=0,len=bytes?.length) {
            if (!arguments.length) {
                const result=this.take(1);
                return result.length ? result[0]&255 : -1;
            }
            check(bytes,off,len);
            const result=this.take(len);
            bytes.set(result,off);
            return result.length || len===0 ? result.length : -1;
        }
        readAllBytes() { return this.take(-1); }
        readNBytes(bytes,off,len) {
            if (arguments.length===1) {
                if (!Number.isInteger(bytes) || bytes<0 || bytes>2147483647) throw new RangeError("IllegalArgumentException");
                return this.take(bytes);
            }
            return Math.max(0,this.read(bytes,off,len));
        }
        skipNBytes(count) {
            if (count>0 && this.skip(count)<count) throw new Error("EOFException");
        }
        markSupported() { return false; }
        mark() {}
        reset() { throw new Error("IOException: mark/reset not supported"); }
        close() {}
    }
    class FileInputStream extends InputStream {
        constructor(file) {
            super();
            if (!(file instanceof File || typeof file==="string")) throw new TypeError("Expected a file or path");
            this.handle=__lease(call("openInput",String(file)),10);
        }
        nativeId() {
            if (!this.handle) throw new Error("IOException: Stream Closed");
            return this.handle();
        }
        take(n) {
            const bytes=__inputBytes(this.nativeId(),n);
            return new Int8Array(bytes.buffer,bytes.byteOffset,bytes.byteLength);
        }
        available() { return call("input",this.nativeId(),"available"); }
        skip(n) { return call("input",this.nativeId(),"skip",Math.trunc(Number(n))); }
        position() { return call("input",this.nativeId(),"position"); }
        seek(pos) { call("input",this.nativeId(),"reset",pos); }
        close() {
            if (this.handle) call("input",this.handle(),"close");
            this.handle=null;
        }
    }
    class ByteArrayInputStream extends InputStream {
        constructor(bytes,off=0,len=bytes.length) {
            super();
            check(bytes,off,0);
            if (!Number.isInteger(len) || len<0) throw new RangeError("IllegalArgumentException");
            this.bytes=new Int8Array(bytes.buffer,bytes.byteOffset,bytes.byteLength);
            this.pos=this.start=off;
            this.end=Math.min(off+len,bytes.length);
        }
        nativeId() { return null; }
        take(n) {
            const start=this.pos;
            this.pos=n<0 ? this.end : Math.min(this.end,start+n);
            return this.bytes.slice(start,this.pos);
        }
        available() { return this.end-this.pos; }
        skip(n) {
            const count=Math.min(this.available(),Math.max(0,Math.trunc(Number(n))));
            this.pos+=count;
            return count;
        }
        position() { return this.pos; }
        seek(pos) { this.pos=pos; }
        markSupported() { return true; }
        mark() { this.start=this.pos; }
        reset() { this.pos=this.start; }
    }
    class BufferedInputStream extends InputStream {
        constructor(input,size=8192) {
            super();
            if (!(input instanceof InputStream)) throw new TypeError("Expected InputStream");
            if (size<=0) throw new RangeError("IllegalArgumentException");
            this.source=input;
            this.size=size;
        }
        input() {
            if (!this.source) throw new Error("IOException: Stream closed");
            return this.source;
        }
        nativeId() { return this.input().nativeId(); }
        position() { return this.input().position(); }
        seek(pos) { this.input().seek(pos); }
        take(n) { return this.input().take(n); }
        available() { return this.input().available(); }
        skip(n) { return this.input().skip(Math.min(Math.max(0,Number(n)),this.available())); }
        markSupported() { return true; }
        mark(limit) { this.start=this.position(); this.limit=Math.max(this.size,limit|0); }
        reset() {
            if (this.start==null || this.position()-this.start>this.limit)
                throw new Error("IOException: Resetting to invalid mark");
            this.seek(this.start);
        }
        close() { this.source?.close(); this.source=null; }
    }
    Files.newInputStream=path=>new FileInputStream(String(path));
    Files.readAllBytes=path=>{
        const input=Files.newInputStream(path);
        try { return input.readAllBytes(); } finally { input.close(); }
    };
    function load(format,name,input) {
        if (input instanceof File) return call("loadModel",input.path,format,name);
        if (!(input instanceof InputStream) || format==="bo3" || name==null)
            throw new TypeError("Unsupported object loader arguments");
        try {
            const id=input.nativeId();
            if (id!=null) return call("loadInput",id,format,String(name));
            return JSON.parse(__loadObjectBytes(format,String(name),input.readAllBytes()));
        } finally {
            input.close();
        }
    }
    function register(types) {
        for (const type of [InputStream,ByteArrayInputStream,FileInputStream,BufferedInputStream]) {
            const name="java.io."+type.name;
            Object.assign(type,{getName:()=>name,getSimpleName:()=>type.name,isInstance:v=>v instanceof type});
            types.set(name,type);
        }
    }
    return {load,register};
};
