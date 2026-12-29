// SPDX-License-Identifier: GPL-3.0-or-later
// JavaBeans event delivery for script-visible WorldPainter objects.
globalThis.__propertyBindings=function({File,ArrayList,HashSet,types}) {
    class PropertyChangeEvent {
        constructor(source,name,oldValue,newValue) {
            if (source==null) throw new TypeError("null source");
            Object.assign(this,{source,name,oldValue,newValue,propagationId:null});
        }
        getClass() { return this.constructor; }
        getSource() { return this.source; }
        getPropertyName() { return this.name; }
        getOldValue() { return this.oldValue; }
        getNewValue() { return this.newValue; }
        getPropagationId() { return this.propagationId; }
        setPropagationId(id) { this.propagationId=id; }
    }
    class IndexedPropertyChangeEvent extends PropertyChangeEvent {
        constructor(source,name,oldValue,newValue,index) {
            super(source,name,oldValue,newValue);
            this.index=index|0;
        }
        getIndex() { return this.index; }
    }
    class PropertyChangeListener {
        constructor(listener) {
            this.propertyChange=typeof listener==="function" ? listener : listener.propertyChange.bind(listener);
        }
    }
    class PropertyChangeListenerProxy extends PropertyChangeListener {
        constructor(name,listener) {
            super(listener);
            this.name=name;
            this.listener=listener;
        }
        getPropertyName() { return this.name; }
        getListener() { return this.listener; }
    }
    function equal(a,b) {
        if (a===b) return true;
        if (a==null || b==null) return a==null && b==null;
        if (Array.isArray(a) && Array.isArray(b)) return a.length===b.length && a.every((v,i)=>equal(v,b[i]));
        if (a instanceof HashSet && b instanceof HashSet) return a.size()===b.size() && a.containsAll(b);
        if (a instanceof File && b instanceof File) return a.getPath()===b.getPath();
        return !!a.equals?.(b);
    }
    class PropertyChangeSupport {
        constructor(source) {
            if (source==null) throw new TypeError("null source");
            this.source=source;
            this.groups=new Map();
        }
        addPropertyChangeListener(...args) {
            if (args.length===1 && args[0] instanceof PropertyChangeListenerProxy)
                return this.addPropertyChangeListener(args[0].name,args[0].listener);
            const named=args.length>1, key=named ? args[0] : null;
            let listener=args.at(-1);
            while (listener instanceof PropertyChangeListenerProxy) listener=listener.listener;
            if (listener==null || (named && key==null)) return;
            if (!this.groups.has(key)) this.groups.set(key,[]);
            this.groups.get(key).push(listener);
        }
        removePropertyChangeListener(...args) {
            if (args.length===1 && args[0] instanceof PropertyChangeListenerProxy)
                return this.removePropertyChangeListener(args[0].name,args[0].listener);
            const named=args.length>1, key=named ? args[0] : null;
            if (named && key==null) return;
            let listener=args.at(-1);
            while (listener instanceof PropertyChangeListenerProxy) listener=listener.listener;
            const list=this.groups.get(key), i=list?.indexOf(listener);
            if (i>=0) list.splice(i,1);
            if (!list?.length) this.groups.delete(key);
        }
        getPropertyChangeListeners(name) {
            if (arguments.length) return name==null ? [] : Array.from(this.groups.get(name) ?? []);
            const result=Array.from(this.groups.get(null) ?? []);
            for (const [key,list] of this.groups) if (key!=null) {
                for (const item of list) result.push(new PropertyChangeListenerProxy(key,item));
            }
            return result;
        }
        hasListeners(key) { return this.groups.has(null) || this.groups.has(key); }
        fireIndexedPropertyChange(name,index,oldValue,newValue) {
            this.firePropertyChange(new IndexedPropertyChangeEvent(this.source,name,oldValue,newValue,index));
        }
        firePropertyChange(name,oldValue,newValue) {
            const event=name instanceof PropertyChangeEvent ? name : new PropertyChangeEvent(this.source,name,oldValue,newValue);
            if (event.oldValue!=null && event.newValue!=null && equal(event.oldValue,event.newValue)) return;
            const list=[...(this.groups.get(null) ?? [])];
            if (event.name!=null) list.push(...(this.groups.get(event.name) ?? []));
            for (const listener of list) {
                if (typeof listener==="function") listener(event);
                else listener.propertyChange(event);
            }
        }
    }
    for (const [name,type] of Object.entries({PropertyChangeEvent,IndexedPropertyChangeEvent,PropertyChangeListener,PropertyChangeListenerProxy,PropertyChangeSupport}))
        types.set("java.beans."+name,type);

    // Use the getter on both sides of the write to report the converted Java
    // value (e.g. a float or enum) and only notify after a successful write.
    function watch(target,names,changed) {
        const support=new PropertyChangeSupport(target);
        for (const method of ["addPropertyChangeListener","removePropertyChangeListener"]) {
            Object.defineProperty(target,method,{value:support[method].bind(support)});
        }
        for (const name of names) {
            const suffix=name[0].toUpperCase()+name.slice(1);
            const get=target["get"+suffix] ?? target["is"+suffix];
            const set=target["set"+suffix];
            target["set"+suffix]=function(value) {
                const old=get.call(this);
                if (equal(old,value)) return;
                set.call(this,value);
                const current=get.call(this);
                if (equal(old,current)) return;
                if (name!=="lastViewPosition" && name!=="importedFrom") changed?.();
                if (support.hasListeners(name)) {
                    // World2 stores dontAskToConvertToAnvil with inverse polarity.
                    if (name==="askToConvertToAnvil") support.firePropertyChange(name,current,old);
                    else support.firePropertyChange(name,old,current);
                }
            };
        }
        return support;
    }

    class Overlay {
        constructor(file) {
            if (!(file instanceof File)) throw new TypeError("Expected File");
            this.file=file.getAbsoluteFile();
            this.data={scale:1,transparency:0.5,offsetX:0,offsetY:0,enabled:true};
            this.image=null;
            watch(this,["scale","transparency","offsetX","offsetY","enabled","image"]);
        }
        getClass() { return Overlay; }
        getFile() { return this.file; }
        getImage() { return this.image; }
        setImage(image) { this.image=image; }
        getScale() { return this.data.scale; }
        setScale(n) { this.data.scale=Math.fround(n); }
        getTransparency() { return this.data.transparency; }
        setTransparency(n) { this.data.transparency=Math.fround(n); }
        getOffsetX() { return this.data.offsetX; }
        setOffsetX(x) { this.data.offsetX=x|0; }
        getOffsetY() { return this.data.offsetY; }
        setOffsetY(y) { this.data.offsetY=y|0; }
        isEnabled() { return this.data.enabled; }
        setEnabled(value) { this.data.enabled=!!value; }
        static restore({path,...data}) {
            const overlay=new Overlay(new File(path));
            overlay.data=data;
            return overlay;
        }
    }
    types.set("org.pepsoft.worldpainter.Overlay",Overlay);
    const overlays=new WeakMap();
    function bindOverlays(d,invoke,callbacks) {
        let list,view,previous;
        const read=()=>invoke("getProperty","overlays");
        const records=()=>list.map(o=>({path:o.file.getPath(),...o.data}));
        function flush() {
            if (!list) return;
            const rows=records(), snapshot=JSON.stringify(rows);
            if (snapshot===previous) return;
            invoke("setProperty","overlays",rows);
            previous=snapshot;
        }
        function transform(t) {
            flush();
            invoke("transformOverlays",[t.turns,t.dx,t.dy,t.scale]);
            if (!list) return;
            const rows=read();
            previous=JSON.stringify(rows);
            const original=Array.from(list);
            rows.forEach((row,i)=>{
                const overlay=original[i];
                overlay.setOffsetX(row.offsetX);
                overlay.setOffsetY(row.offsetY);
                overlay.setScale(row.scale);
                overlay.setEnabled(row.enabled);
            });
        }
        overlays.set(d,{flush,transform});
        d.getOverlays=()=>{
            if (!list) {
                list=ArrayList.from(read(),Overlay.restore);
                previous=JSON.stringify(records());
                const reject=()=>{throw new Error("UnsupportedOperationException");};
                view=new Proxy(list,{set:reject,deleteProperty:reject,defineProperty:reject});
            }
            return view;
        };
        d.addOverlay=overlay=>{
            if (!(overlay instanceof Overlay)) throw new TypeError("Expected Overlay");
            d.getOverlays();
            const index=list.push(overlay)-1;
            d.changed();
            callbacks.overlay("overlayAdded",index,overlay);
            return index;
        };
        d.removeOverlay=index=>{
            d.getOverlays();
            if (!Number.isInteger(index) || index<0 || index>=list.length) throw new RangeError("Invalid overlay index");
            const [overlay]=list.splice(index,1);
            d.changed();
            callbacks.overlay("overlayRemoved",index,overlay);
        };
    }
    return {equal,watch,bindOverlays,overlays};
};
