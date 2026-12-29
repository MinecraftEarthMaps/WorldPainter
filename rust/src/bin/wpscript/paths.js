// SPDX-License-Identifier: GPL-3.0-or-later
// Keep lexical path operations local. Relative paths remain relative to the
// process working directory, including in files evaluated with load().
globalThis.__pathBindings=function(call,sep) {
    const windows=sep==="\\";
    const key=s=>windows?s.toLowerCase():s;
    function rootOf(path) {
        if (!windows) return path.startsWith("/")?"/":"";
        return path.match(/^(?:\\\\[^\\]+\\[^\\]+\\?|[A-Za-z]:\\?|\\)/)?.[0] ?? "";
    }
    function clean(raw,strict) {
        if (strict && raw.includes("\0")) throw new Error("InvalidPathException: Nul character not allowed");
        if (windows) {
            const unc=/^[\\/]{2}/.test(raw);
            raw=(unc?"\\":"")+raw.replace(/[\\/]+/g,"\\");
            if (strict && /[<>:"|?*\x00-\x1f]/.test(raw.replace(/^[A-Za-z]:/,"")))
                throw new Error("InvalidPathException: "+raw);
            if (unc) {
                const share=/^\\\\[^\\]+\\[^\\]+$/.test(raw);
                if (share && strict) raw+=sep;
                if (strict && !/^\\\\[^\\]+\\[^\\]+\\/.test(raw))
                    throw new Error("InvalidPathException: incomplete UNC path");
            }
        } else raw=raw.replace(/\/+/g,"/");
        return raw.endsWith(sep) && raw.length>rootOf(raw).length ? raw.slice(0,-1) : raw;
    }
    function absolute(path) {
        const root=rootOf(path);
        return windows ? root.length>2 : !!root;
    }
    function parent(path) {
        const root=rootOf(path);
        if (path===root) return null;
        const index=path.lastIndexOf(sep);
        return index<root.length ? root||null : path.slice(0,index);
    }
    function basename(path) {
        return path.slice(Math.max(rootOf(path).length,path.lastIndexOf(sep)+1));
    }
    function compare(a,b) {
        a=key(a); b=key(b);
        for (let i=0;i<Math.min(a.length,b.length);i++) {
            const delta=a.charCodeAt(i)-b.charCodeAt(i);
            if (delta) return delta;
        }
        return a.length-b.length;
    }
    function hash(s) {
        let h=0;
        for (let i=0;i<s.length;i++) h=(Math.imul(h,31)+s.charCodeAt(i))|0;
        return h;
    }
    class Path {
        constructor(first,...rest) {
            if (first==null || rest.some(p=>p==null)) throw new TypeError("Null path");
            this.path=clean([first,...rest].map(String).filter(Boolean).join(sep),true);
            Object.freeze(this);
        }
        static of(first,...more) {
            return new Path(first,...(more.length===1 && Array.isArray(more[0]) ? more[0] : more));
        }
        toString() { return this.path; }
        toJSON() { return this.path; }
        toFile() { return new File(this.path); }
        isAbsolute() { return absolute(this.path); }
        getRoot() { const root=rootOf(this.path); return root?new Path(root):null; }
        getFileName() { return this.path && this.path===rootOf(this.path)?null:new Path(basename(this.path)); }
        getParent() { const p=parent(this.path); return p==null?null:new Path(p); }
        names() {
            if (!this.path) return [""];
            const tail=this.path.slice(rootOf(this.path).length);
            return tail?tail.split(sep):[];
        }
        getNameCount() { return this.names().length; }
        getName(index) { return this.subpath(index,index+1); }
        subpath(start,end) {
            const names=this.names();
            if (start<0 || end>names.length || start>=end) throw new Error("IllegalArgumentException");
            return new Path(names.slice(start,end).join(sep));
        }
        *[Symbol.iterator]() { for (const name of this.names()) yield new Path(name); }
        resolve(other) {
            const child=other instanceof Path?other:new Path(other);
            if (child.isAbsolute() || !this.path) return child;
            if (!child.path) return this;
            const root=rootOf(this.path),otherRoot=rootOf(child.path);
            if (windows && otherRoot===sep) return new Path(root+child.path);
            if (otherRoot && key(otherRoot)!==key(root.slice(0,2))) return child;
            const joiner=windows && /^[A-Za-z]:$/.test(this.path)?"":sep;
            return new Path(this.path+joiner+child.path.slice(otherRoot.length));
        }
        resolveSibling(other) { return (this.getParent()??new Path("")).resolve(other); }
        normalize() {
            const names=[],root=rootOf(this.path);
            for (const name of this.names()) {
                if (!name || name===".") continue;
                if (name==="..") {
                    if (names.length && names.at(-1)!=="..") {names.pop();continue;}
                    if (root.endsWith(sep)) continue;
                }
                names.push(name);
            }
            return new Path(root+names.join(sep));
        }
        startsWith(other) {
            const p=other instanceof Path?other:new Path(other);
            if (key(rootOf(p.path))!==key(rootOf(this.path))) return false;
            const names=this.names();
            return p.names().every((v,i)=>i<names.length && key(v)===key(names[i]));
        }
        endsWith(other) {
            const p=other instanceof Path?other:new Path(other);
            if (rootOf(p.path)) return this.equals(p);
            const names=this.names(),tail=p.names(),offset=names.length-tail.length;
            return offset>=0 && tail.every((v,i)=>key(v)===key(names[offset+i]));
        }
        relativize(other) {
            if (!(other instanceof Path) || key(rootOf(this.path))!==key(rootOf(other.path)))
                throw new Error("IllegalArgumentException: different roots");
            if (this.equals(other)) return new Path("");
            if (!this.path) return other;
            const a=this.normalize(),b=other.normalize();
            const left=a.path?a.names():[],right=b.path?b.names():[];
            let i=0;
            while (i<left.length && i<right.length && key(left[i])===key(right[i])) i++;
            if (left[i]==="..") throw new Error("IllegalArgumentException: unable to compute relative path");
            return new Path([...left.slice(i).map(()=>".."),...right.slice(i)].join(sep));
        }
        toAbsolutePath() { return this.isAbsolute()?this:new Path(call("absolute",this.path)); }
        toRealPath() { return new Path(call("realPath",this.path)); }
        equals(other) { return other instanceof Path && key(other.path)===key(this.path); }
        compareTo(other) { return compare(this.path,other.path); }
        hashCode() {
            if (windows) return hash(this.path.toUpperCase());
            let h=0;
            for (const c of encodeURIComponent(this.path).match(/%..|./g) ?? [])
                h=(Math.imul(h,31)+(c[0]==="%"?parseInt(c.slice(1),16):c.charCodeAt(0)))|0;
            return h;
        }
    }
    class File {
        constructor(path,child) {
            if (arguments.length===1 && path==null || arguments.length>1 && child==null)
                throw new TypeError("NullPointerException");
            if (arguments.length===1 || path==null) this.path=clean(String(path??child),false);
            else {
                const base=clean(String(path),false)||sep;
                this.path=clean(base+(base.endsWith(sep)?"":sep)+String(child),false);
            }
        }
        getName() { return basename(this.path); }
        listFiles(filter) {
            const files=call("listFiles",this.path)?.map(path=>new File(path)) ?? null;
            if (!files || filter==null) return files;
            const accept=typeof filter==="function"?filter:filter.accept.bind(filter);
            return files.filter(file=>accept.length>1?accept(this,file.getName()):accept(file));
        }
        list(filter) {
            const names=this.listFiles()?.map(f=>f.getName()) ?? null;
            if (!names || filter==null) return names;
            const accept=typeof filter==="function"?filter:filter.accept.bind(filter);
            return names.filter(name=>accept(this,name));
        }
        getPath() { return this.path; }
        isAbsolute() { return absolute(this.path); }
        getAbsolutePath() { return this.isAbsolute()?this.path:call("absolute",this.path); }
        getAbsoluteFile() { return new File(this.getAbsolutePath()); }
        getParent() { return parent(this.path); }
        getParentFile() { const p=this.getParent(); return p==null?null:new File(p); }
        exists() { return call("exists",this.path); }
        isDirectory() { return call("isDirectory",this.path); }
        canRead() { return call("canRead",this.path); }
        canWrite() { return call("canWrite",this.path); }
        mkdirs() { return call("mkdirs",this.path); }
        isFile() { return call("isFile",this.path); }
        getCanonicalPath() { return call("canonical",this.path); }
        getCanonicalFile() { return new File(this.getCanonicalPath()); }
        toString() { return this.path; }
        toPath() { return new Path(this.path); }
        equals(other) { return other instanceof File && key(other.path)===key(this.path); }
        compareTo(other) { return compare(this.path,other.path); }
        hashCode() { return hash(key(this.path))^1234321; }
    }
    File.separator=File.separatorChar=sep;
    File.pathSeparator=File.pathSeparatorChar=windows?";":":";
    return {Path,File,pathKey:key};
};
