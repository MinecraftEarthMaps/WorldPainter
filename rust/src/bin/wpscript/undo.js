// SPDX-License-Identifier: GPL-3.0-or-later
// UndoManager owns one timeline for all registered dimensions. Native frame
// handles retain only shared tile storage and the managed attribute map.
globalThis.__undoBindings=function(events,attributes) {
    const owners=new WeakMap(), standalone=new WeakMap();
    let classes;
    class BufferKey { constructor(methods) { Object.assign(this,methods); } }
    class Cloneable { constructor(methods) { Object.assign(this,methods); } }
    // ObjectUtils.copyObject retains immutable values and map keys. Lists,
    // map values and set elements are recursively copied on first edit.
    function copy(value) {
        if (value==null || typeof value!=="object" || value instanceof classes.Point ||
                value instanceof Number || typeof value.ordinal==="function") return value;
        if (ArrayBuffer.isView(value)) return value.slice();
        if (value instanceof Map) {
            const result=new value.constructor();
            for (const [key,item] of value) result.set(key,copy(item));
            return result;
        }
        if (Array.isArray(value)) {
            const result=new value.constructor();
            for (const item of value) result.push(copy(item));
            return result;
        }
        if (value instanceof classes.HashSet || value instanceof Set) {
            const result=new value.constructor();
            for (const item of value) result.add(copy(item));
            return result;
        }
        if (typeof value.clone==="function") return value.clone();
        throw new TypeError("Unsupported undo buffer type");
    }
    function newFrame() {
        const frame=new Map();
        frame.buffers=new Map();
        frame.id=Symbol();
        return frame;
    }
    // A dimension snapshot follows its current buffers until the frame
    // ends. Never keep discarded script snapshots alive through history.
    function watchSnapshot(d,capture) {
        const state=owners.get(d), manager=state.manager;
        const frame=manager.history[manager.index];
        (frame.captures ??= []).push(new WeakRef(capture));
        const id=frame.id, registration=state.registration;
        return {
            frame:()=>manager.history.some(entry=>entry.id===id),
            registered:tile=>state.manager===manager && state.registration===registration && !state.excluded.has(tile)
        };
    }
    function captureSnapshots(frame) {
        if (!frame.captures) return;
        for (const ref of frame.captures) ref.deref()?.();
        delete frame.captures;
    }
    class Snapshot {
        constructor(manager) {
            this.manager=manager;
            this.id=manager.history[manager.index].id;
            this.cache=new Map();
        }
        getBuffer(key) {
            const i=this.manager.history.findIndex(frame=>frame.id===this.id);
            if (i<0) throw new Error("IllegalStateException: Undo history frame no longer available");
            if (!this.cache.has(key)) this.cache.set(key,this.manager.find(key,i));
            return this.cache.get(key);
        }
    }
    const kinds=["heightMapChanged","terrainChanged","waterLevelChanged",
        "allBitLayerDataChanged","allNonBitlayerDataChanged","seedsChanged"];
    class UndoListener {
        constructor(methods) { Object.assign(this,methods); }
    }
    class UndoManager {
        constructor(undo=null,redo=null,maxFrames=25) {
            if (typeof undo==="number") { maxFrames=undo; undo=null; }
            if ((maxFrames|0)<1) throw new RangeError("Invalid frame count");
            this.limit=maxFrames|0;
            this.history=[newFrame()];
            this.keyListeners=new Map();
            this.writable=new Set();
            this.readable=new Set();
            this.stopAt=new Set();
            this.index=0;
            this.dirty=new Set();
            this.armed=false;
            this.listeners=[];
            this.registerActions(undo,redo);
        }
        registerActions(undo,redo) {
            this.undoAction=undo; this.redoAction=redo;
            this.updateActions();
        }
        unregisterActions() {
            this.undoAction?.setEnabled(false);
            this.redoAction?.setEnabled(false);
            this.undoAction=this.redoAction=null;
        }
        updateActions() {
            this.undoAction?.setEnabled(this.index>0);
            this.redoAction?.setEnabled(this.index+1<this.history.length);
        }
        getMaxFrames() { return this.limit; }
        isDirty() { return this.dirty.size!==0 || this.writable.size!==0; }
        getSnapshot() { return new Snapshot(this); }
        getStopAtClasses() { return Array.from(this.stopAt); }
        setStopAtClasses(...types) { this.stopAt=new Set(types.flat()); }
        addBuffer(key,value,listener=null) {
            this.clearRedo();
            this.history[this.index].buffers.set(key,value);
            this.writable.add(key);
            this.readable.delete(key);
            if (listener!=null) this.keyListeners.set(key,listener);
        }
        removeBuffer(key) {
            this.writable.delete(key);
            this.readable.delete(key);
            this.keyListeners.delete(key);
            for (const frame of this.history) frame.buffers.delete(key);
        }
        find(key,i) {
            for (;i>=0;i--) {
                const buffers=this.history[i].buffers;
                if (buffers.has(key)) return buffers.get(key);
            }
            return null;
        }
        getBuffer(key) {
            if (!this.writable.has(key)) this.readable.add(key);
            return this.find(key,this.index);
        }
        getBufferForEditing(key) {
            if (this.armed) this.savePoint();
            const buffers=this.history[this.index].buffers;
            if (this.writable.has(key)) return buffers.get(key);
            this.clearRedo();
            if (this.readable.delete(key) || !buffers.has(key))
                buffers.set(key,copy(this.find(key,this.index)));
            this.writable.add(key);
            return buffers.get(key);
        }
        shrink() {
            const oldest=this.history.shift();
            const base=this.history[0];
            for (const [key,value] of oldest.buffers)
                if (!base.buffers.has(key)) base.buffers.set(key,value);
            base.clear();
        }
        addListener(listener) { this.listeners.push(listener); }
        removeListener(listener) {
            const i=this.listeners.indexOf(listener);
            if (i>=0) this.listeners.splice(i,1);
        }
        fire(method) { for (const listener of this.listeners.slice()) listener[method]?.(); }
        armSavePoint() {
            if (this.armed) return;
            this.armed=true;
            this.fire("savePointArmed");
        }
        savePoint() {
            captureSnapshots(this.history[this.index]);
            this.clearRedo();
            this.history.push(newFrame());
            if (this.history.length>this.limit) this.shrink();
            this.writable.clear();
            this.index=this.history.length-1;
            this.dirty.clear();
            this.armed=false;
            this.fire("savePointCreated");
            this.updateActions();
        }
        clearRedo() {
            if (this.history.length>this.index+1) {
                this.history.length=this.index+1;
                this.updateActions();
            }
        }
        clear() {
            this.clearRedo();
            while (this.history.length>1) this.shrink();
            this.index=0;
            this.armed=false;
            this.updateActions();
        }
        edit(state,x,y,mask) {
            if (this.armed) this.savePoint();
            this.clearRedo();
            const frame=this.history[this.index];
            if (this.index && !frame.has(state)) {
                if (state.tile) {
                    const tile=state.tile;
                    frame.set(state,{lease:__lease(tile.invoke("undoTileFrame",tile.x,tile.y),9),touched:new Map()});
                } else {
                    attributes.flush(state.d);
                    const lease=__lease(state.invoke("undoFrame"),7);
                    frame.set(state,{lease,touched:new Map()});
                    for (const tile of state.excluded)
                        state.invoke("undoForgetTile",lease(),tile.x,tile.y);
                }
            }
            // Java notifies on a buffer acquired for editing even when all
            // bytes remain identical. Keep one mask per directly edited tile.
            if (this.index && mask) {
                const touched=frame.get(state).touched, key=x+","+y;
                const previous=touched.get(key);
                if (previous) previous[2]|=mask;
                else touched.set(key,[x,y,mask]);
            }
            this.dirty.add(state);
        }
        undo() { return this.move(-1); }
        redo() { return this.move(1); }
        move(delta) {
            const next=this.index+delta;
            if (next<0 || next>=this.history.length) return false;
            captureSnapshots(this.history[this.index]);
            const frame=this.history[Math.max(this.index,next)];
            const pending=[];
            // Restore every dimension before notifying a script. Listeners
            // may read other tiles or start another edit immediately.
            for (const [state,{lease,touched}] of frame) {
                if (state.tile) {
                    const t=state.tile;
                    const mask=t.invoke("undoTileSwap",lease()) | (touched.get(t.x+","+t.y)?.[2] ?? 0);
                    pending.push([state,[[t.x,t.y,mask]]]);
                    continue;
                }
                attributes.flush(state.d);
                const [changed,tiles]=state.invoke("undoSwap",lease());
                if (changed) attributes.invalidateManaged(state.d);
                if (touched.size) {
                    const remaining=new Map(touched);
                    for (const row of tiles) {
                        const key=row[0]+","+row[1];
                        row[2]|=remaining.get(key)?.[2] ?? 0;
                        remaining.delete(key);
                    }
                    for (const row of remaining.values()) tiles.push(row);
                }
                pending.push([state,tiles]);
            }
            const keys=Array.from(frame.buffers.keys());
            this.index=next;
            this.writable.clear();
            this.readable.clear();
            this.dirty.clear();
            this.fire(delta<0 ? "undoPerformed" : "redoPerformed");
            for (const [state,tiles] of pending) for (const [x,y,mask] of tiles) {
                const tile=state.tile ?? state.d.getTile(x,y);
                if (tile) for (let i=0;i<kinds.length;i++) if (mask&(1<<i)) events.notify(tile,kinds[i]);
            }
            for (const key of keys) this.keyListeners.get(key)?.bufferChanged?.(key);
            this.updateActions();
            return true;
        }
    }
    function bind(d,invoke,callbacks) {
        const state={d,invoke,manager:null,excluded:new Set()};
        let remembered=-1;
        d.isUndoAvailable=()=>state.manager!=null;
        d.registerUndoManager=manager=>{
            if (!(manager instanceof UndoManager)) throw new TypeError("Expected UndoManager");
            if (state.manager) d.unregisterUndoManager();
            for (const tile of Array.from(standalone.get(d)?.keys() ?? [])) unregisterTile(tile);
            state.excluded.clear();
            state.manager=manager;
            state.registration=Symbol();
            owners.set(d,state);
            manager.addListener(d);
            manager.clearRedo();
            manager.dirty.add(state);
        };
        d.unregisterUndoManager=()=>{
            for (const tile of Array.from(standalone.get(d)?.keys() ?? [])) unregisterTile(tile);
            state.excluded.clear();
            if (!state.manager) return;
            state.manager.removeListener(d);
            state.manager.dirty.delete(state);
            for (const frame of state.manager.history) frame.delete(state);
            state.manager=null;
            owners.delete(d);
        };
        d.rememberChanges=()=>{
            remembered=d.getChangeNo();
            if (state.manager?.isDirty()) state.manager.savePoint();
            else state.manager?.armSavePoint();
        };
        d.undoChanges=()=>{
            if (remembered!==-1) {
                callbacks.count(remembered-d.getChangeNo());
                remembered=-1;
            }
            return state.manager?.isDirty() ? state.manager.undo() : false;
        };
        d.armSavePoint=()=>state.manager?.armSavePoint();
        d.clearUndo=()=>{ remembered=-1; state.manager?.clear(); };
        d.clearRedo=()=>state.manager?.clearRedo();
        for (const name of ["savePointArmed","savePointCreated","undoPerformed","redoPerformed"])
            d[name]=()=>{};
    }
    function unregisterTile(tile) {
        const d=tile.d;
        const entries=standalone.get(d);
        const own=entries?.get(tile);
        if (own) {
            for (const frame of own.manager.history) frame.delete(own);
            own.manager.removeListener(tile);
            own.manager.dirty.delete(own);
            entries.delete(tile);
            if (!entries.size) standalone.delete(d);
        }
        const state=owners.get(d);
        if (state && !state.excluded.has(tile)) {
            state.excluded.add(tile);
            remove(d,tile.x,tile.y);
        }
    }
    function registerTile(tile,manager) {
        if (!(manager instanceof UndoManager)) throw new TypeError("Expected UndoManager");
        unregisterTile(tile);
        const d=tile.d;
        if (!standalone.has(d)) standalone.set(d,new Map());
        const own={tile,manager};
        standalone.get(d).set(tile,own);
        manager.addListener(tile);
        manager.clearRedo();
        manager.dirty.add(own);
    }
    function detach(tile) {
        unregisterTile(tile);
        owners.get(tile.d)?.excluded.delete(tile);
    }
    function tracked(d) { return owners.has(d) || standalone.has(d); }
    function edit(d,x,y,mask=0,lookup=false) {
        const state=owners.get(d), entries=standalone.get(d);
        if (!state && !entries) return;
        if (lookup && !d.isTilePresent(x,y)) return;
        const selected=tile=>x===undefined || (tile.x===x && tile.y===y);
        if (state && (x===undefined || !state.excluded.size || !Array.from(state.excluded).some(selected)))
            state.manager.edit(state,x,y,mask);
        if (entries) for (const [tile,own] of entries)
            if (selected(tile)) own.manager.edit(own,x,y,mask);
    }
    function remove(d,x,y) {
        const state=owners.get(d);
        if (state) for (const frame of state.manager.history) {
            const entry=frame.get(state);
            if (entry) {
                entry.touched.delete(x+","+y);
                state.invoke("undoForgetTile",entry.lease(),x,y);
            }
        }
    }
    function add(d) {
        const state=owners.get(d);
        if (state) { state.manager.clearRedo(); state.manager.dirty.add(state); }
    }
    function register(types) {
        classes={Point:types.get("java.awt.Point"),HashSet:types.get("java.util.HashSet")};
        for (const [name,type] of Object.entries({BufferKey,Cloneable,Snapshot}))
            types.set("org.pepsoft.util.undo."+name,type);
        types.set("org.pepsoft.util.undo.UndoManager",UndoManager);
        types.set("org.pepsoft.util.undo.UndoListener",UndoListener);
    }
    return {bind,edit,remove,add,register,tracked,watchSnapshot,registerTile,unregisterTile,detach};
};
