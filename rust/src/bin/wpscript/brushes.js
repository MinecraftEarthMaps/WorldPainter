// SPDX-License-Identifier: GPL-3.0-or-later
// Core brush contracts used by Dimension.TileVisitationBuilder.
globalThis.__brushBindings = function(types,enumType,Rectangle) {
    const BrushShape=enumType(["CIRCLE","SQUARE","BITMAP","CUSTOM"]);
    class Brush {
        constructor(methods) {
            if (methods) Object.assign(this,methods);
        }
        getClass() { return this.constructor; }
    }
    class AbstractBrush extends Brush {
        constructor(name) {
            super();
            this.name=name;
            this.box=new Rectangle();
        }
        getName() { return this.name; }
        getEffectiveRadius() { return this.getRadius(); }
        getBoundingBox() {
            const r=this.getEffectiveRadius();
            if (r!==-this.box.x) this.box.setBounds(-r,-r,2*r+1,2*r+1);
            return this.box;
        }
        clone() {
            return Object.assign(Object.create(Object.getPrototypeOf(this)),this,{box:new Rectangle(this.box)});
        }
    }
    class LineBrush extends AbstractBrush {
        static of(brush,dx,dy) { return new LineBrush(brush,dx|0,dy|0); }
        constructor(brush,dx,dy) {
            super(brush.getName());
            this.brush=brush;
            this.radius=brush.getRadius();
            this.level=brush.getLevel();
            this.originalRadius=brush.getEffectiveRadius();
            // Java integer division rounds toward zero for negative endpoints.
            this.vx=-Math.trunc(dx/2);
            this.vy=-Math.trunc(dy/2);
            this.dx=dx;
            this.dy=dy;
            this.effective=Math.max(Math.abs(this.vx),Math.abs(this.vy),Math.abs(this.vx+dx),Math.abs(this.vy+dy));
            const r=brush.getBoundingBox();
            this.box.setBounds(r.x-Math.abs(this.vx),r.y-Math.abs(this.vy),r.width+Math.abs(dx),r.height+Math.abs(dy));
        }
        distance(x,y) {
            const {vx,vy,dx,dy}=this;
            const length=dx*dx+dy*dy;
            const t=length ? Math.max(0,Math.min(1,((x-vx)*dx+(y-vy)*dy)/length)) : 0;
            const u=x-(vx+t*dx),v=y-(vy+t*dy);
            return Math.round(Math.sqrt(u*u+v*v))|0;
        }
        getStrength(x,y) {
            const d=this.distance(x|0,y|0);
            return d<=this.originalRadius ? Math.fround(this.brush.getStrength(0,d)) : 0;
        }
        getFullStrength(x,y) {
            const d=this.distance(x|0,y|0);
            return d<=this.originalRadius ? Math.fround(this.brush.getFullStrength(0,d)) : 0;
        }
        getRadius() { return this.radius; }
        getEffectiveRadius() { return this.effective; }
        getLevel() { return this.level; }
        getBoundingBox() { return this.box; }
        getBrushShape() { return BrushShape.CUSTOM; }
        clone() { throw new Error("UnsupportedOperationException"); }
        setLevel() { throw new Error("UnsupportedOperationException"); }
        setRadius() { throw new Error("UnsupportedOperationException"); }
    }
    for (const [name,type] of Object.entries({Brush,AbstractBrush,LineBrush,BrushShape}))
        types.set("org.pepsoft.worldpainter.brushes."+name,type);
};
