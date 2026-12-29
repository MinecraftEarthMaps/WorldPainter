// SPDX-License-Identifier: GPL-3.0-or-later
// Dimension.WPGarden and the seed graph shared by Tile and RiverGenerator.
globalThis.__gardenBindings=function({seedId,types,call,Dimension,Tile,Point3i,builtins,HashSet,ArrayList,events,undo,dimensionIds}) {
    const gardens=new WeakMap(), registries=new Map(), category=builtins.get("GardenCategory");
    const lava=builtins.get("FloodWithLava"), wp="org.pepsoft.worldpainter.";
    let nextId=1;
    class Seed {
        constructor(garden,seed,parent,location,time,category) {
            this[seedId]=nextId++;
            Object.assign(this,{garden,seed:BigInt(seed),parent,location,category,sprouted:time===0,
                time:time>0 ? Math.max(1,Math.trunc(time*(Math.random()+0.6))) : -time});
        }
        getClass() { return this.constructor; }
        getGarden() { return this.garden; }
        getParent() { return this.parent; }
        getLocation() { return this.location; }
        isFinished() { return this.time<=0; }
        isSprouted() { return this.sprouted; }
        neutralise() { this.time=0; }
        tick() {
            if (this.parent && !this.parent.sprouted) {
                if (this.parent.isFinished()) this.neutralise();
            } else if (this.time>0 && --this.time===0) {
                this.sprouted=this.sprout();
                if (!this.sprouted) this.garden.removeSeed(this);
            }
        }
        buildFirstPass() {}
        buildSecondPass() {}
        transform(t) { t.transformInPlace(this.location); }
        clone() { return Object.assign(Object.create(Object.getPrototypeOf(this)),this); }
        equals(other) { return other instanceof Seed && this[seedId]===other[seedId]; }
        hashCode() { return (this[seedId]^Math.floor(this[seedId]/4294967296)); }
    }
    class PathNode extends Seed {}
    class Registry {
        constructor(wi) { this.wi=wi; this.handles=new WeakMap(); this.nodes=new Map(); }
        register(id,node) { this.nodes.set(id,node); this.handles.set(node,id); }
        read(id,garden) {
            if (!id) return null;
            if (this.nodes.has(id)) return this.nodes.get(id);
            const data=call("gardenSeed",this.wi,id);
            const node=Object.create(data.river ? RiverNode.prototype : Seed.prototype);
            this.register(id,node);
            Object.assign(node,{garden,location:new Point3i(data.location),seed:BigInt(data.seed),
                category:data.category,time:data.time,sprouted:data.sprouted,area:data.area,
                parent:this.read(data.parent,garden),child:this.read(data.child,garden)});
            node[seedId]=nextId++;
            return node;
        }
        handle(node) {
            if (!node) return 0;
            if (this.handles.has(node)) return this.handles.get(node);
            if (!(node instanceof RiverNode)) throw new TypeError("Unsupported seed class");
            const id=call("gardenSeed",this.wi,null);
            this.register(id,node);
            this.write(id,node);
            return id;
        }
        write(id,node) {
            const {x,y,z}=node.location;
            call("gardenSeed",this.wi,id,[this.handle(node.parent),this.handle(node.child),
                [x,y,z],node.area,node.time,node.sprouted]);
        }
        flush() { for (const [id,node] of this.nodes) this.write(id,node); }
        refresh() {
            // Tile.transform shares the seed objects and moves their points in place.
            for (const [id,node] of this.nodes) {
                const {location}=call("gardenSeed",this.wi,id);
                [node.location.x,node.location.y,node.location.z]=location;
            }
        }
    }
    function registry(tile) {
        const [wi]=dimensionIds.get(tile.d);
        if (!registries.has(wi)) registries.set(wi,new Registry(wi));
        return registries.get(wi);
    }
    const sets=new WeakMap();
    // Seeds use the same hashCode spread and bucket traversal as layers.
    const seedOrder=events.orderedLayers;
    class SeedSet extends HashSet {
        constructor(tile,items) { super(items); this.tile=tile; }
        persist() {
            if (!this.tile) return;
            const t=this.tile,r=registry(t);
            t.invoke("tileSeeds",t.x,t.y,Array.from(this,node=>r.handle(node)));
        }
        add(seed) { const added=super.add(seed); if (added) this.persist(); return added; }
        remove(seed) { const removed=super.remove(seed); if (removed) this.persist(); return removed; }
        clear() { super.clear(); this.persist(); }
        clone() { return new HashSet(seedOrder(Array.from(this),1)); }
    }
    Tile.prototype.getSeeds=function() {
        const ids=this.invoke("tileSeeds",this.x,this.y);
        if (ids==null) { sets.delete(this); return null; }
        const r=registry(this);
        const nodes=seedOrder(ids.map(id=>r.read(id,this.d.getGarden())));
        const set=sets.get(this) ?? new SeedSet(this);
        set.members=new HashSet(nodes).members;
        sets.set(this,set);
        return set;
    };
    function change(tile,seed,plant) {
        undo.edit(tile.d,tile.x,tile.y);
        const set=tile.getSeeds() ?? new SeedSet(tile);
        sets.set(tile,set);
        if (plant) HashSet.prototype.add.call(set,seed); else HashSet.prototype.remove.call(set,seed);
        set.persist();
        events.notify(tile,"seedsChanged");
    }
    Tile.prototype.plantSeed=function(seed) { change(this,seed,true); return true; };
    Tile.prototype.removeSeed=function(seed) { change(this,seed,false); };

    class Garden {
        constructor(d) { this.d=d; this.active=new Map(); }
        clearLayer(x,y,layer,r) {
            for (let i=-r;i<=r;i++) for (let j=-r;j<=r;j++) this.d.setLayerValueAt(layer,x+i,y+j,0);
        }
        setCategory(x,y,value) { this.d.setLayerValueAt(category,x,y,value); }
        getCategory(x,y) { return this.d.getLayerValueAt(category,x,y); }
        getHeight(x,y) { return this.d.getHeightAt(x,y); }
        getIntHeight(x,y) { return this.d.getIntHeightAt(x,y); }
        flooded(x,y) { return this.d.getWaterLevelAt(x,y)>this.getIntHeight(x,y); }
        isOccupied(x,y) { return this.getCategory(x,y)!==0 || this.flooded(x,y); }
        isWater(x,y) { return this.getCategory(x,y)===5 || (this.flooded(x,y) && !this.d.getBitLayerValueAt(lava,x,y)); }
        isLava(x,y) { return this.flooded(x,y) && this.d.getBitLayerValueAt(lava,x,y); }
        getSeeds() {
            const all=new HashSet();
            // Unlike findSeeds, WPGarden.getSeeds calls addAll unconditionally.
            for (const tile of this.d.getTiles()) {
                const seeds=tile.getSeeds();
                if (seeds==null) throw new Error("NullPointerException: tile seeds");
                all.addAll(seeds);
            }
            return new HashSet(seedOrder(Array.from(all)));
        }
        findSeeds(type,x,y,r) {
            const found=new ArrayList();
            for (let i=(x-r)>>7;i<=((x+r)>>7);i++) for (let j=(y-r)>>7;j<=((y+r)>>7);j++) {
                for (const seed of this.d.getTile(i,j)?.getSeeds() ?? []) {
                    const p=seed.location;
                    if (seed.getClass()===type && Math.trunc(Math.fround(Math.hypot(p.x-x,p.y-y)))<=r) found.add(seed);
                }
            }
            return found;
        }
        plantSeed(seed) {
            const x=seed.location.x>>7,y=seed.location.y>>7;
            if (!this.d.getTileForEditing(x,y)?.plantSeed(seed)) return false;
            this.active.set(x+","+y,[x,y]);
            return true;
        }
        removeSeed(seed) { this.d.getTileForEditing(seed.location.x>>7,seed.location.y>>7)?.removeSeed(seed); }
        tick() {
            for (const [x,y] of call("scaleOrder",Array.from(this.active.values()),true)) {
                for (const node of this.d.getTile(x,y)?.getSeeds()?.clone() ?? []) node.tick();
            }
            for (const [key,[x,y]] of this.active) {
                const seeds=this.d.getTile(x,y)?.getSeeds();
                if (!seeds || Array.from(seeds).every(s=>s.isFinished())) this.active.delete(key);
            }
            return !this.active.size;
        }
        neutralise() {
            for (const [x,y] of this.active.values()) for (const node of this.d.getTile(x,y)?.getSeeds() ?? [])
                if (!node.isFinished()) node.neutralise();
            this.active.clear();
        }
    }
    Dimension.prototype.getGarden=function() {
        if (!gardens.has(this)) gardens.set(this,new Garden(this));
        return gardens.get(this);
    };

    let rings;
    function segment(node,carve) {
        const a=node.parent.location,b=node.location;
        return call("riverSegment",[a.x,a.y],[b.x,b.y],node.area,carve);
    }
    function lowestDry(snapshot,x,y) {
        const min=snapshot.getMinHeight();
        let lowest=2147483647;
        for (let i=x-1;i<=x+1;i++) for (let j=y-1;j<=y+1;j++) {
            if (i===x && j===y) continue;
            const h=snapshot.getIntHeightAt(i,j);
            if (h>=snapshot.getWaterLevelAt(i,j) && h<lowest) {
                if (h===min) return h;
                lowest=h;
            }
        }
        return lowest;
    }
    class RiverNode extends PathNode {
        constructor(garden,start,end,child=null) {
            const parent=start instanceof RiverNode ? start : null;
            super(garden,0n,parent,parent ? end : start,1,5);
            this.area=parent ? parent.area : end;
            this.child=child;
            if (parent) parent.child=this;
        }
        getOrigin() {
            let node=this;
            while (node.parent) node=node.parent;
            return node;
        }
        getSlope(x,y) {
            const h=(i,j)=>this.garden.getIntHeight(x+i,y+j);
            return Math.max(...[[1,0],[1,1],[0,1],[1,-1]].map(([i,j])=>Math.abs((h(-i,-j)-h(i,j))|0)));
        }
        draw() {
            for (const [x,y] of segment(this,false)) this.garden.setCategory(x,y,this.category);
        }
        sprout() {
            const {garden:g,location:{x,y},parent}=this;
            const stop=this.child!=null || g.isWater(x,y);
            if (parent) this.draw();
            if (stop) return !!parent;
            rings ??= call("riverRings");
            let radius=1;
            for (const ring of rings) {
                radius+=2;
                let h=g.getHeight(x,y),low=null;
                for (const [dx,dy] of ring) {
                    const value=g.getHeight(x+dx,y+dy);
                    if (value<h) { h=value; low=new Point3i(x+dx,y+dy,-1); }
                }
                if (!low) continue;
                let own=0;
                for (const other of g.findSeeds(RiverNode,low.x,low.y,radius)) {
                    if (other.getOrigin()===this.getOrigin()) {
                        if (++own<2) continue;
                        return true;
                    }
                    g.plantSeed(new RiverNode(g,this,other.location,other.child));
                    const seen=new Set();
                    for (let n=other.child;n && !seen.has(n);n=n.child) {
                        seen.add(n);
                        n.area=(n.area+this.area)|0;
                        n.draw();
                    }
                    return true;
                }
                g.plantSeed(new RiverNode(g,this,low));
                return true;
            }
            return !!parent;
        }
        apply(d,snapshot,processed) {
            const path=[];
            for (let n=this;n && !processed.contains(n);n=n.child) {
                processed.add(n);
                path.push(n);
                if (!n.parent) continue;
                for (const [x,y] of segment(n,true)) {
                    const lowest=lowestDry(snapshot,x,y);
                    d.setHeightAt(x,y,(lowest-1)|0);
                    d.setWaterLevelAt(x,y,Math.max(d.getWaterLevelAt(x,y),lowest));
                }
            }
            for (const node of path.reverse()) node.garden.removeSeed(node);
        }
    }
    class RiverGenerator {
        constructor(d) { this.d=d; }
        generateRivers(tile) {
            const d=this.d;
            if (tile) {
                for (const [x,y] of call("riverSources",String(d.getSeed()),[tile.getX(),tile.getY()]))
                    this.generateRiver(x,y);
                return;
            }
            d.setEventsInhibited(true);
            try {
                const UndoManager=types.get("org.pepsoft.util.undo.UndoManager");
                d.registerUndoManager(new UndoManager(2));
                this.snapshot=d.getSnapshot();
                d.armSavePoint();
                this.garden=d.getGarden();
                for (const t of d.getTiles()) this.generateRivers(t);
                while (!this.garden.tick()) {}
                for (const n of this.garden.getSeeds()) if (n instanceof RiverNode && !n.parent)
                    n.apply(d,this.snapshot,new HashSet());
            } finally {
                this.snapshot=this.garden=null;
                d.unregisterUndoManager();
                d.setEventsInhibited(false);
            }
        }
        generateRiver(x,y) {
            const water=this.snapshot.getWaterLevelAt(x,y);
            const height=Math.max(-2147483648,Math.min(2147483647,Math.round(this.snapshot.getHeightAt(x,y))));
            if (water<=height) this.garden.plantSeed(new RiverNode(this.garden,new Point3i(x,y,-1),1));
        }
    }
    for (const type of [Garden,Seed,PathNode]) types.set(wp+"gardenofeden."+type.name,type);
    for (const type of [RiverNode,RiverGenerator]) types.set(wp+"themes.impl.fancy."+type.name,type);
    return {flush:wi=>registries.get(wi)?.flush(),refresh:wi=>registries.get(wi)?.refresh()};
};
