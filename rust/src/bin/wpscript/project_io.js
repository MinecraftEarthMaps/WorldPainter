// SPDX-License-Identifier: GPL-3.0-or-later
// WorldIO uses caller-owned streams. SaveWorldOp alone manages file backups.
globalThis.__projectIO=function({call,types,File,Files,enumType,HashMap,World2,worlds,syncWorld,savedHistory,customMaterials,wrapWorld}) {
    const InputStream=types.get("java.io.InputStream");
    class JavaException extends Error {
        constructor(message,cause=null) {
            super(message);
            this.name=this.constructor.getName();
            this.cause=cause;
        }
        getMessage() { return this.message; }
        getCause() { return this.cause; }
        getClass() { return this.constructor; }
    }
    class ClassCastException extends JavaException {}
    class IOException extends JavaException {}
    class ObjectStreamException extends IOException {}
    class EOFException extends IOException {}
    class ZipException extends IOException {}
    class StreamCorruptedException extends ObjectStreamException {}
    class NotSerializableException extends ObjectStreamException {}
    class FileNotFoundException extends IOException {}
    class UnloadableWorldException extends Error {
        constructor(message,cause,metadata) {
            super(message);
            this.name=UnloadableWorldException.getName();
            this.cause=arguments.length===2 ? null : cause;
            this.metadata=arguments.length===2 ? cause : metadata;
        }
        getClass() { return UnloadableWorldException; }
        getMessage() { return this.message; }
        getCause() { return this.cause; }
        getMetadata() { return this.metadata; }
    }
    function ioError(error) {
        if (error instanceof IOException) return error;
        const message=error.message ?? String(error);
        const prefix="java.io.NotSerializableException: ";
        return message.startsWith(prefix) ? new NotSerializableException(message.slice(prefix.length)) : new IOException(message);
    }
    class OutputStream {
        getClass() { return this.constructor; }
        nativeId() { return null; }
        write(bytes,off=0,len=bytes?.length) {
            if (typeof bytes==="number") return this.put(Int8Array.of(bytes));
            if (!(bytes instanceof Int8Array || bytes instanceof Uint8Array)) throw new TypeError("Expected byte[]");
            if (off<0 || len<0 || off+len>bytes.length) throw new RangeError("IndexOutOfBoundsException");
            this.put(new Int8Array(bytes.buffer,bytes.byteOffset+off,len));
        }
        flush() {}
        close() {}
    }
    class FileOutputStream extends OutputStream {
        constructor(file,append=false,options=null) {
            super();
            if (!(file instanceof File || typeof file==="string")) throw new TypeError("Expected File or path");
            const mode=options ?? ["CREATE",append?"APPEND":"TRUNCATE_EXISTING"];
            try { this.handle=__lease(call("openOutput",String(file),mode),11); }
            catch (error) { throw new FileNotFoundException(error.message); }
        }
        nativeId() {
            if (!this.handle) throw new IOException("Stream Closed");
            return this.handle();
        }
        put(bytes) {
            try { __outputBytes(this.nativeId(),bytes); }
            catch (error) { throw ioError(error); }
        }
        close() {
            if (this.handle) call("closeOutput",this.handle());
            this.handle=null;
        }
    }
    class ByteArrayOutputStream extends OutputStream {
        constructor(size=32) {
            super();
            if (size<0) throw new RangeError("Negative initial size: "+size);
            this.data=new Int8Array(size);
            this.count=0;
        }
        put(bytes) {
            const size=this.count+bytes.length;
            if (size>this.data.length) {
                const next=new Int8Array(Math.max(size,this.data.length*2));
                next.set(this.data);
                this.data=next;
            }
            this.data.set(bytes,this.count);
            this.count=size;
        }
        size() { return this.count; }
        reset() { this.count=0; }
        toByteArray() { return this.data.slice(0,this.count); }
        writeTo(out) { out.write(this.data,0,this.count); }
    }
    class BufferedOutputStream extends OutputStream {
        constructor(output,size=8192) {
            super();
            if (!(output instanceof OutputStream)) throw new TypeError("Expected OutputStream");
            if (size<=0) throw new RangeError("Buffer size <= 0");
            this.out=output;
            this.buffer=new Int8Array(size);
            this.count=0;
        }
        drain() {
            if (!this.out) throw new IOException("Stream Closed");
            if (this.count) this.out.write(this.buffer,0,this.count);
            this.count=0;
        }
        put(bytes) {
            if (!this.out) throw new IOException("Stream Closed");
            if (this.count+bytes.length>this.buffer.length) this.drain();
            if (bytes.length>=this.buffer.length) {
                this.out.write(bytes);
            } else {
                this.buffer.set(bytes,this.count);
                this.count+=bytes.length;
            }
        }
        flush() { this.drain(); this.out.flush(); }
        nativeId() { this.flush(); return this.out.nativeId(); }
        close() {
            if (!this.out) return;
            const out=this.out;
            try { this.flush(); }
            finally { this.out=null; out.close(); }
        }
    }
    types.set("java.nio.file.StandardOpenOption",enumType(["READ","WRITE","APPEND","TRUNCATE_EXISTING",
        "CREATE","CREATE_NEW","DELETE_ON_CLOSE","SPARSE","SYNC","DSYNC"]));
    Files.newOutputStream=(path,...options)=>{
        const opts=options.flat().map(String);
        if (opts.includes("READ") || (opts.includes("APPEND") && opts.includes("TRUNCATE_EXISTING")))
            throw new RangeError("Invalid output options");
        return new FileOutputStream(String(path),false,opts.length ? opts : null);
    };
    InputStream.prototype.transferTo=function(out) {
        const bytes=new Int8Array(16384);
        let total=0, n;
        while ((n=this.read(bytes))!==-1) { out.write(bytes,0,n); total+=n; }
        return total;
    };
    function header(metadata) {
        if (metadata==null) return null;
        const result=new HashMap(Object.entries(metadata));
        const key=World2.METADATA_KEY_TIMESTAMP;
        if (result.get(key)!=null) result.set(key,new JavaDate(result.get(key)));
        return result;
    }
    function readProject(info) {
        if (!info.failure) return wrapWorld(info);
        const {failure,detail,metadata}=info;
        if (failure==="IOException") throw new IOException(detail);
        if (failure==="unexpected") throw new UnloadableWorldException(detail,header(metadata));
        const type={EOFException,ZipException,StreamCorruptedException}[failure];
        const cause=new type(detail);
        throw new UnloadableWorldException(failure+" while loading world",cause,header(metadata));
    }
    class WorldIO {
        constructor(world=null) { this.setWorld(world); }
        getClass() { return WorldIO; }
        getWorld() { return this.world; }
        setWorld(world) {
            if (world!=null && !worlds.has(world)) throw new TypeError("Expected World2");
            this.world=world;
        }
        load(input) {
            if (!(input instanceof InputStream)) throw new TypeError("Expected InputStream");
            this.world=null;
            try {
                const id=input.nativeId();
                const info=id==null ? JSON.parse(__loadProjectBytes(input.readAllBytes())) : call("loadProjectInput",id);
                this.world=readProject(info);
            } catch (error) {
                if (error instanceof UnloadableWorldException) throw error;
                throw ioError(error);
            } finally { input.close(); }
        }
        save(out) { this.write(out,false); }
        saveCompartmentalised(out) { this.write(out,true); }
        write(out,archive) {
            if (!(out instanceof OutputStream)) throw new TypeError("Expected OutputStream");
            try {
                if (!this.world) throw new TypeError("World is null");
                syncWorld(this.world);
                const request=JSON.stringify([worlds.get(this.world),savedHistory(this.world),customMaterials,archive]);
                const id=out.nativeId();
                try {
                    const bytes=__saveProject(request,id ?? -1);
                    if (id==null) out.write(new Int8Array(bytes.buffer,bytes.byteOffset,bytes.byteLength));
                } catch (error) { throw ioError(error); }
            } finally { out.close(); }
        }
    }
    class JavaDate extends Date {
        getClass() { return JavaDate; }
        equals(other) { return other instanceof JavaDate && other.getTime()===this.getTime(); }
    }
    function register(name,type) {
        Object.assign(type,{getName:()=>name,getSimpleName:()=>name.split(".").pop(),isInstance:v=>v instanceof type});
        types.set(name,type);
    }
    for (const type of [IOException,ObjectStreamException,NotSerializableException,FileNotFoundException,
        OutputStream,FileOutputStream,ByteArrayOutputStream,BufferedOutputStream]) register("java.io."+type.name,type);
    register("java.lang.ClassCastException",ClassCastException);
    register("java.io.EOFException",EOFException);
    register("java.io.StreamCorruptedException",StreamCorruptedException);
    register("java.util.zip.ZipException",ZipException);
    register("org.pepsoft.worldpainter.WorldIO",WorldIO);
    register("org.pepsoft.worldpainter.UnloadableWorldException",UnloadableWorldException);
    register("java.util.Date",JavaDate);
    Object.assign(World2,{METADATA_KEY_NAME:"name",METADATA_KEY_WP_VERSION:"org.pepsoft.worldpainter.wp.version",
        METADATA_KEY_WP_BUILD:"org.pepsoft.worldpainter.wp.build",METADATA_KEY_TIMESTAMP:"org.pepsoft.worldpainter.timestamp",
        METADATA_KEY_PLUGINS:"org.pepsoft.worldpainter.plugins"});
    function assetError(kind,file,message) {
        if (message==="invalid terrain file" || message==="not a layer") {
            return [file+" is not a WorldPainter custom "+kind+" file",new ClassCastException(message)];
        }
        const type=/gzip|deflate/i.test(message) ? ZipException
            : /truncated|unexpected end|failed to fill whole buffer/i.test(message) ? EOFException
            : /serialization header|wire handle|stream token/i.test(message) ? StreamCorruptedException : IOException;
        return ["I/O error while loading "+kind+" "+file,new type(message)];
    }
    return {ioError,assetError,header,readProject,UnloadableWorldException};
};
