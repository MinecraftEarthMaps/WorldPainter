// SPDX-License-Identifier: GPL-3.0-or-later
// Tile.Listener and Dimension.Listener live in the same JS context as the
// script. Dispatch after the native call returns so callbacks may edit again.
globalThis.__tileEvents = function(fixedSet,createSet) {
    class TileListener {
        constructor(methods) { Object.assign(this,methods); }
    }
    class DimensionListener {
        constructor(methods) { Object.assign(this,methods); }
    }
    const listeners=new WeakMap(), pending=new WeakMap();
    function add(source,listener) {
        let list=listeners.get(source);
        if (!list) {
            // Dimension registers itself on attachment. Materialise that
            // entry only for tiles whose listeners are visible to the script.
            list=source.d && !source.lease ? [source.d] : [];
            listeners.set(source,list);
        }
        list.push(listener);
    }
    function remove(source,listener) {
        const list=listeners.get(source), i=list?.indexOf(listener);
        if (i>=0) list.splice(i,1);
    }
    function fire(source,method,...args) {
        const list=listeners.get(source);
        if (list) {
            for (const listener of list.slice()) listener[method]?.(source,...args);
        } else if (source.d && !source.lease) source.d.changed();
    }
    function notify(tile,method,layer) {
        if (tile.isEventsInhibited()) {
            let queue=pending.get(tile);
            if (!queue) {
                queue={layers:new Set()};
                pending.set(tile,queue);
            }
            if (layer) queue.layers.add(layer);
            else queue[method]=true;
        } else if (layer) {
            fire(tile,"layerDataChanged",fixedSet(layer));
        } else fire(tile,method);
    }
    function release(tile) {
        const queue=pending.get(tile);
        if (!queue) return;
        pending.delete(tile);
        for (const method of ["heightMapChanged","terrainChanged","waterLevelChanged"]) {
            if (queue[method]) notify(tile,method);
        }
        if (queue.layers.size) fire(tile,"layerDataChanged",fixedSet(...queue.layers));
        if (queue.seedsChanged) notify(tile,"seedsChanged");
    }
    function bindDimension(d) {
        let changes=0;
        d.getChangeNo=()=>changes;
        d.changed=()=>{ changes++; };
        for (const name of ["heightMapChanged","terrainChanged","waterLevelChanged","layerDataChanged",
                "allBitLayerDataChanged","allNonBitlayerDataChanged","seedsChanged"]) d[name]=d.changed;
        d.addDimensionListener=listener=>add(d,listener);
        d.removeDimensionListener=listener=>remove(d,listener);
        let batch=null;
        return {
            count(n) { changes+=n; },
            listening:()=>!!listeners.get(d)?.length,
            begin() { batch={tilesAdded:createSet(),tilesRemoved:createSet()}; },
            transformed() {
                const old=batch;
                batch=null;
                fire(d,"tilesAdded",old.tilesAdded);
            },
            end() {
                const old=batch;
                batch=null;
                fire(d,"tilesAdded",old.tilesAdded);
                old.tilesAdded.clear();
                fire(d,"tilesRemoved",old.tilesRemoved);
                old.tilesRemoved.clear();
            },
            single(method,tile) {
                if (batch) batch[method].add(tile);
                else if (listeners.get(d)?.length) fire(d,method,fixedSet(tile));
            },
            overlay(method,index,overlay) { fire(d,method,index,overlay); },
            many(method,tiles) { fire(d,method,tiles); }
        };
    }
    return {TileListener,DimensionListener,add,remove,notify,release,bindDimension,
        observed(tile) {
            const list=listeners.get(tile);
            return tile.isEventsInhibited() || (list && (list.length!==1 || list[0]!==tile.d));
        },
        attach(tile,d) { listeners.get(tile)?.push(d); }};
};
