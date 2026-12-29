// SPDX-License-Identifier: GPL-3.0-or-later
// Direct WorldPainter calls use the native exporter's column rules. Keep
// world I/O in script space so custom MinecraftWorld implementations work.
globalThis.__postProcessorBindings=function({types,register,Material,stateMaterial,JavaExportSettings}) {
    const processColumns=__postProcessColumns;
    delete globalThis.__postProcessColumns;
    const root="org.pepsoft.worldpainter.";
    const disabled=key=>String(types.get("java.lang.System").getProperty(root+key)).toLowerCase()==="false";
    function options(settings) {
        const s=settings instanceof JavaExportSettings ? settings : new JavaExportSettings();
        const modes=s.modes.slice();
        if (disabled("supportSand")) modes[2]="LEAVE_FLOATING";
        return {modes,flowWater:s.isFlowWater(),flowLava:s.isFlowLava(),
            persistent:s.isMakeAllLeavesPersistent(),removePlants:s.isRemovePlants()};
    }
    function materialTable() {
        const ids=new Map(), palette=[];
        return {
            id(m) {
                if (!ids.has(m)) {
                    ids.set(m,palette.length);
                    const props=Object.entries(m.properties).map(([k,v])=>k+"="+v).join(",");
                    palette.push({state:m.name+(props ? "["+props+"]" : ""),index:m.index ?? -1});
                }
                return ids.get(m);
            },
            lookup:id=>palette[id]
        };
    }
    const decode=(state,index)=>index<0 ? stateMaterial(state) : Material.getByCombinedIndex(index);
    const containsWater=m=>m.containsWater() || m.isNamed("minecraft:water");
    const containsLava=m=>m.isNamed("minecraft:lava");
    function contained(world,x,y,z,below,fluid) {
        if (fluid(below)) return true;
        if (!below.solid) return false;
        const closed=m=>fluid(m) || m.solid;
        return closed(world.getMaterialAt(x,y-1,z)) && closed(world.getMaterialAt(x+1,y,z))
            && closed(world.getMaterialAt(x,y+1,z)) && closed(world.getMaterialAt(x-1,y,z));
    }
    function flow(world,x,y,low,high,legacy,settings) {
        const top=Math.min(high,world.getHighestNonAirBlock(x,y));
        for (let z=low+1;z<=top;z++) {
            const m=legacy ? world.getBlockTypeAt(x,y,z) : world.getMaterialAt(x,y,z);
            const water=settings.flowWater && (legacy ? m===9 : containsWater(m));
            if (!water && !(settings.flowLava && (legacy ? m===11 : containsLava(m)))) continue;
            if (contained(world,x,y,z,world.getMaterialAt(x,y,z-1),water ? containsWater : containsLava)) continue;
            if (legacy) world.setMaterialAt(x,y,z,Material.get(m-1,world.getDataAt(x,y,z)));
            else world.markForUpdateWorld(x,y,z);
        }
    }
    class PostProcessor {
        static get enabled() { return !disabled("enforceBlockRules"); }
        getClass() { return this.constructor; }
        postProcess(world,area,settings,receiver=null) {
            if (!PostProcessor.enabled) return;
            const Box=types.get("org.pepsoft.util.Box");
            const min=world.getMinHeight(), max=world.getMaxHeight();
            let box=area instanceof Box ? area : new Box(area.x,area.x+area.width,area.y,area.y+area.height,min,max);
            receiver?.setMessage("Post processing exported blocks (first pass)");
            if (world instanceof types.get(root+"objects.MinecraftWorldObject")) {
                const extent=world.getVolume();
                extent.intersect(box);
                if (extent.isEmpty()) return;
                box=extent;
            }
            const x0=box.getX1(), y0=box.getY1(), x1=box.getX2(), y1=box.getY2();
            const low=Math.max(min,box.getZ1()), high=Math.min(max,box.getZ2())-1;
            const legacy=this instanceof Java1_2PostProcessor;
            const config=options(settings), table=materialTable();
            const fraction=x=>Math.fround(Math.fround(x-x0+1)/Math.fround(x1-x0));
            const empty=(x,y,z)=>legacy ? world.getBlockTypeAt(x,y,z)===0 : world.getMaterialAt(x,y,z).empty;
            processColumns({...config,min,max,lo:[x0,y0,low],hi:[x1-1,y1-1,high],version:legacy ? 1343 : 2230,
                lookup:table.lookup,
                read(x,y) {
                    const top=Math.min(high,world.getHighestNonAirBlock(x,y));
                    if (top<low) return null;
                    const samples=[], isolated=[];
                    // Gravity can move a block below the box. The extra level
                    // above it is needed for double plants and fire support.
                    for (let z=min;z<=Math.min(max-1,top+1);z++) {
                        const m=legacy ? Material.get(world.getBlockTypeAt(x,y,z),world.getDataAt(x,y,z))
                            : world.getMaterialAt(x,y,z) ?? Material.AIR;
                        samples.push(table.id(m));
                        if (z>=low && z<=top && (legacy ? m.blockType===51 : m.isNamed("minecraft:fire"))
                            && empty(x-1,y,z) && empty(x+1,y,z) && empty(x,y-1,z) && empty(x,y+1,z)) isolated.push(z);
                    }
                    return {samples,isolated,top};
                },
                write(x,y,z,state,index) {
                    // The numbered processor only changes the persistence bit on leaves.
                    if (legacy && ((index>>4)===18 || (index>>4)===161)) world.setDataAt(x,y,z,index&15);
                    else world.setMaterialAt(x,y,z,decode(state,index));
                },
                progress(x) { receiver?.setProgress(Math.fround(fraction(x)*(legacy ? 1 : 0.75))); }
            });
            if (config.flowWater || config.flowLava) {
                receiver?.setMessage("Post processing exported blocks (fluids pass)");
                for (let x=x0;x<x1;x++) {
                    for (let y=y0;y<y1;y++) flow(world,x,y,low,high,legacy,config);
                    receiver?.setProgress(Math.fround(0.75+fraction(x)*0.25));
                }
            } else receiver?.setProgress(1);
        }
    }
    class Java1_2PostProcessor extends PostProcessor {}
    class Java1_15PostProcessor extends PostProcessor {}
    register(root+"exporting.PostProcessor",PostProcessor);
    register(root+"platforms.Java1_2PostProcessor",Java1_2PostProcessor);
    register(root+"platforms.Java1_15PostProcessor",Java1_15PostProcessor);
    register(root+"exporting.Java1_2PostProcessor",class extends Java1_2PostProcessor {});
    return {options,materialTable,decode,PostProcessor};
};
