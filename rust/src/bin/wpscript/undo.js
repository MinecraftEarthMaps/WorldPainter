// SPDX-License-Identifier: GPL-3.0-or-later
// UndoManager owns one timeline for all registered dimensions. Native frame
// handles retain only shared tile storage and the managed attribute map.
globalThis.__undoBindings=function(events,attributes) {
    const owners=new WeakMap();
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
            this.history=[new Map()];
            this.index=0;
            this.dirty=this.armed=false;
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
        isDirty() { return this.dirty; }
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
            this.clearRedo();
            this.history.push(new Map());
            if (this.history.length>this.limit) {
                this.history.shift();
                this.history[0].clear();
            }
            this.index=this.history.length-1;
            this.dirty=this.armed=false;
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
            this.history=[new Map()];
            this.index=0;
            this.armed=false;
            this.updateActions();
        }
        edit(state) {
            if (this.armed) this.savePoint();
            this.clearRedo();
            const frame=this.history[this.index];
            if (this.index && !frame.has(state)) {
                attributes.flush(state.d);
                frame.set(state,__lease(state.invoke("undoFrame"),7));
            }
            this.dirty=true;
        }
        undo() { return this.move(-1); }
        redo() { return this.move(1); }
        move(delta) {
            const next=this.index+delta;
            if (next<0 || next>=this.history.length) return false;
            const frame=this.history[Math.max(this.index,next)];
            const pending=[];
            // Restore every dimension before notifying a script. Listeners
            // may read other tiles or start another edit immediately.
            for (const [state,lease] of frame) {
                attributes.flush(state.d);
                const [changed,tiles]=state.invoke("undoSwap",lease());
                if (changed) attributes.invalidateManaged(state.d);
                pending.push([state,tiles]);
            }
            this.index=next;
            this.dirty=false;
            this.fire(delta<0 ? "undoPerformed" : "redoPerformed");
            for (const [state,tiles] of pending) for (const [x,y,mask] of tiles) {
                const tile=state.d.getTile(x,y);
                if (tile) for (let i=0;i<kinds.length;i++) if (mask&(1<<i)) events.notify(tile,kinds[i]);
            }
            this.updateActions();
            return true;
        }
    }
    function bind(d,invoke,callbacks) {
        const state={d,invoke,manager:null};
        let remembered=-1;
        d.isUndoAvailable=()=>state.manager!=null;
        d.registerUndoManager=manager=>{
            if (!(manager instanceof UndoManager)) throw new TypeError("Expected UndoManager");
            if (state.manager) d.unregisterUndoManager();
            state.manager=manager;
            owners.set(d,state);
            manager.addListener(d);
            manager.clearRedo();
            manager.dirty=true;
        };
        d.unregisterUndoManager=()=>{
            if (!state.manager) return;
            state.manager.removeListener(d);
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
    function edit(d) {
        const state=owners.get(d);
        if (state) state.manager.edit(state);
    }
    function remove(d,x,y) {
        const state=owners.get(d);
        if (state) for (const frame of state.manager.history) {
            const lease=frame.get(state);
            if (lease) state.invoke("undoForgetTile",lease(),x,y);
        }
    }
    function add(d) {
        const manager=owners.get(d)?.manager;
        if (manager) { manager.clearRedo(); manager.dirty=true; }
    }
    function register(types) {
        types.set("org.pepsoft.util.undo.UndoManager",UndoManager);
        types.set("org.pepsoft.util.undo.UndoListener",UndoListener);
    }
    return {bind,edit,remove,add,register};
};
