// SPDX-License-Identifier: GPL-3.0-or-later
globalThis.__geometryBindings=function(types,Point,ArrayList) {
    const geometry=globalThis.__geometry;
    delete globalThis.__geometry;
    const name="org.pepsoft.worldpainter.util.GeometryUtil";
    const callback=v=>typeof v==="function" ? v : v.visit.bind(v);
    class GeometryUtil {
        static visitCircle(radius,v) { return geometry.circle(radius|0,callback(v)); }
        static visitFilledCircle(radius,v) { return geometry.disk(radius|0,callback(v)); }
        static visitAllOfFilledCircle(radius,v) { geometry.clipped(radius,callback(v)); }
        static getFilledCircleCoordinates(radius) {
            const points=new ArrayList();
            geometry.clipped(radius,(x,y)=>points.add(new Point(x,y)));
            return points;
        }
        static getDistancesToCentre(radius) {
            const r=Math.ceil(Math.fround(radius)), width=2*r+1;
            if (width<0) throw new RangeError("NegativeArraySizeException");
            const distances=Array.from({length:width},()=>new Float32Array(width));
            for (let x=0;x<=r;x++) for (let y=0;y<=r;y++) {
                const d=Math.sqrt((x*x+y*y)|0);
                distances[r+x][r+y]=distances[r+x][r-y]=distances[r-x][r+y]=distances[r-x][r-y]=d;
            }
            return distances;
        }
        static visitFilledSphere(radius,v) { return geometry.sphere(radius|0,callback(v)); }
        static visitFilledAbsoluteSphere(x,y,z,radius,v) { return geometry.absolute(x,y,z,radius,callback(v)); }
        static visitLine(x,y,u,v,every,visitor) {
            if (arguments.length===5) { visitor=every; every=1; }
            return geometry.line(x|0,y|0,u|0,v|0,every|0,callback(visitor));
        }
    }
    types.set(name,GeometryUtil);
    for (const key of ["LineVisitor","PlaneVisitor","AllPlaneVisitor","VolumeVisitor","AbsoluteVolumeVisitor"]) {
        const Visitor=class { constructor(v) { this.visit=callback(v); } };
        Object.defineProperty(Visitor,"name",{value:key});
        GeometryUtil[key]=Visitor;
        types.set(name+"$"+key,Visitor);
    }
    for (const sig of ["int,int,int,int,","int,int,int,int,int,"])
        GeometryUtil["visitLine("+sig+name+"$LineVisitor)"]=GeometryUtil.visitLine;
};
