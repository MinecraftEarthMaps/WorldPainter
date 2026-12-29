// SPDX-License-Identifier: GPL-3.0-or-later
globalThis.__exporterBindings=function({call,types,enumType,HashMap,fixedSet,wrapLayer,File,worlds,syncWorld,
    WorldExportSettings,JavaExportSettings,HistoryEntry,System,Configuration,mcemExports,ScriptException,bundled}) {
    const observedExport=globalThis.__observedExport;
    delete globalThis.__observedExport;
    class OperationCancelled extends Error {
        constructor(message,cause=null) {
            super(String(message));
            this.name="OperationCancelled";
            this.cause=cause;
        }
        getMessage() { return this.message; }
        getCause() { return this.cause; }
    }
    class ProgressReceiver {
        constructor(methods) { Object.assign(this,methods); }
    }
    ProgressReceiver.OperationCancelled=OperationCancelled;
    types.set("org.pepsoft.util.ProgressReceiver",ProgressReceiver);
    types.set("org.pepsoft.util.ProgressReceiver$OperationCancelled",OperationCancelled);
    const exportProgress=globalThis.__exportProgress(types,ProgressReceiver);
    delete globalThis.__exportProgress;
    class AtomicLong {
        constructor(value=0) { this.set(value); }
        get() { return this.value; }
        set(value) { this.value=BigInt.asIntN(64,BigInt(value)); }
        getAndSet(value) { const old=this.value; this.set(value); return old; }
        compareAndSet(expected,value) {
            if (BigInt(expected)!==this.value) return false;
            this.set(value);
            return true;
        }
        getAndAdd(delta) { return this.getAndSet(this.value+BigInt(delta)); }
        addAndGet(delta) { this.getAndAdd(delta); return this.value; }
        incrementAndGet() { return this.addAndGet(1); }
        decrementAndGet() { return this.addAndGet(-1); }
        getAndIncrement() { return this.getAndAdd(1); }
        getAndDecrement() { return this.getAndAdd(-1); }
        intValue() { return Number(BigInt.asIntN(32,this.value)); }
        longValue() { return this.value; }
        doubleValue() { return Number(this.value); }
        floatValue() { return Math.fround(Number(this.value)); }
        toString() { return String(this.value); }
    }
    const labels={
        TERRAIN_GENERATION:["Terrain","Generating terrain, water and lava"],
        POST_PROCESSING:["Post processing","Post-processing all chunks"],
        BORDER_CHUNKS:["Border chunks","Creating border chunks"],
        SEEDS:["Seeds","Exporting seeds"],
        BLOCK_PROPERTIES:["Block properties","Calculating light and/or leaf distances"],
        DISK_WRITING:["Saving","Saving chunks to disk"],
        FIXUPS:["Fixups","Fixing up region boundaries"]
    };
    const Stage=enumType(Object.keys(labels),name=>({
        getName:()=>labels[name][0],getDescription:()=>labels[name][1]
    }));
    class Stats {
        constructor(data={}) {
            for (const key of ["surfaceArea","landArea","waterArea","size","time"]) this[key]=data[key] ?? 0;
            this.timings=new HashMap();
            for (const [key,nanos] of data.timings ?? []) {
                const stage=typeof key==="string"?Stage.valueOf(key):wrapLayer(key);
                this.timings.set(stage,new AtomicLong(nanos));
            }
        }
        getClass() { return Stats; }
    }
    class WorldExporter {
        getWorld() { return this.world; }
        selectBackupDir(baseDir,name=null) {
            return new File(call("selectBackupDir",String(baseDir),name==null?null:String(name)));
        }
    }
    class AbstractWorldExporter extends WorldExporter {}
    // Bundled WPCore consults this flag only for tile eviction. Its
    // Dimension.removeTileForEviction implementation keeps all tiles.
    if (bundled) Object.defineProperty(AbstractWorldExporter.prototype,"setSkipUndo",{
        value(skip) { this.skipUndo=!!skip; }
    });
    class JavaWorldExporter extends AbstractWorldExporter {
        constructor(world,settings=null) {
            super();
            if (!worlds.has(world)) throw new TypeError("Expected World2");
            if (settings!=null && !(settings instanceof WorldExportSettings)) throw new TypeError("Expected WorldExportSettings");
            this.world=world;
            this.settings=settings ?? world.getExportSettings() ?? new WorldExportSettings();
        }
        getClass() { return JavaWorldExporter; }
        export(baseDir,name,backupDir=null,progress=null) {
            return run(this,baseDir,String(name),backupDir,progress,true);
        }
    }
    function run(exporter,baseDir,name,backupDir,progress,stats) {
        const world=exporter.world;
        const selection=exporter.settings;
        if (selection.getTilesToExport()!=null && Array.from(selection.getDimensionsToExport() ?? []).length!==1)
            throw new RangeError("If a tile selection is active then exactly one dimension must be selected");
        syncWorld(world,true);
        const property=key=>System.getProperty("org.pepsoft.worldpainter."+key);
        const disabled=key=>String(property(key)).toLowerCase()==="false";
        const args=["exportWorld",worlds.get(world),String(baseDir),{
            name,selection:stats?selection:null,backup:backupDir==null?null:String(backupDir),stats,
            mcem:mcemExports.has(world),threads:property("threads") ?? Configuration.getInstance()?.getMaxThreadCount()?.toString() ?? null,
            disableBlockRules:disabled("enforceBlockRules"),leaveSandFloating:disabled("supportSand")
        }];
        const result=progress ? JSON.parse(observedExport(JSON.stringify(args),exportProgress(world,progress))) : call(...args);
        const file=new File(result.path);
        if (result.dimension==null) world.addHistoryEntry(HistoryEntry.WORLD_EXPORTED_FULL,name,file);
        else world.addHistoryEntry(HistoryEntry.WORLD_EXPORTED_PARTIAL,name,file,world.getDimension(result.dimension).getName());
        return stats ? new HashMap(result.stats.map(([id,data])=>[id,new Stats(data)])) : null;
    }
    for (const type of [WorldExporter,AbstractWorldExporter,JavaWorldExporter])
        types.set("org.pepsoft.worldpainter.exporting."+type.name,type);
    class ChunkCreationResult {
        constructor() {
            this.chunk=null;
            this.stats=new Stats();
            this.errors=this.warnings=null;
        }
        getClass() {return ChunkCreationResult;}
    }
    class ChunkFactory {
        static [Symbol.hasInstance](value) {
            return value instanceof (types.get("org.pepsoft.worldpainter.exporting.WorldPainterChunkFactory"));
        }
        static isInstance(value) {return value instanceof ChunkFactory;}
    }
    Object.assign(ChunkFactory,{Stage,Stats,ChunkCreationResult});
    types.set("org.pepsoft.minecraft.ChunkFactory",ChunkFactory);
    types.set("org.pepsoft.minecraft.ChunkFactory$ChunkCreationResult",ChunkCreationResult);
    types.set("org.pepsoft.minecraft.ChunkFactory$Stage",Stage);
    types.set("org.pepsoft.minecraft.ChunkFactory$Stats",Stats);
    types.set("java.util.concurrent.atomic.AtomicLong",AtomicLong);
    const manager=types.get("org.pepsoft.worldpainter.plugins.PlatformManager").getInstance();
    const DataType=enumType(["REGION","ENTITIES","POI"]);
    types.set("org.pepsoft.minecraft.DataType",DataType);
    const plugin=types.get("org.pepsoft.worldpainter.DefaultPlugin");
    const Version=types.get("org.pepsoft.util.Version");
    const v118=new Version(1,18), v261=new Version(26,1);
    const regions=fixedSet(DataType.REGION), withEntities=fixedSet(DataType.REGION,DataType.ENTITIES);
    class JavaPlatformProvider {
        createChunk(platform,x,z,min,max) {
            const chunk=name=>types.get("org.pepsoft.minecraft."+name);
            if (platform.getAttribute(plugin.ATTRIBUTE_MC_VERSION).isAtLeast(v118))
                return new (chunk("MC118AnvilChunk"))(x,z,min,max);
            if (min!==0) throw new RangeError("minHeight "+min);
            const type=platform===plugin.JAVA_MCREGION ? "MCRegionChunk"
                : platform===plugin.JAVA_ANVIL ? "MC12AnvilChunk" : "MC115AnvilChunk";
            return new (chunk(type))(x,z,max);
        }
        getPostProcessor(platform) {
            const legacy=platform===plugin.JAVA_MCREGION || platform===plugin.JAVA_ANVIL;
            const type=types.get("org.pepsoft.worldpainter.platforms."+(legacy ? "Java1_2PostProcessor" : "Java1_15PostProcessor"));
            return new type();
        }
        getDataTypes(platform) {
            return platform.getAttribute(plugin.ATTRIBUTE_MC_VERSION).isAtLeast(v118) ? withEntities : regions;
        }
        getDimensions(platform,dir) {
            return Int32Array.from([0,1,2].filter(id=>{
                const folder=new File(this.getDimensionDir(platform,dir,id),"region");
                return folder.isDirectory() && folder.listFiles()?.length>0;
            }));
        }
        getRegionFiles(platform,regionDir,type) {
            if (platform===plugin.JAVA_MCREGION) {
                if (type!==DataType.REGION) throw new RangeError("Only REGION data type is supported");
                return regionDir.listFiles((dir,name)=>/^r\.-?\d+\.-?\d+\.mcr$/.test(name));
            }
            const folder=new File(regionDir.getParentFile() ?? ".",type.name().toLowerCase());
            return folder.listFiles((dir,name)=>/^r\.-?\d+\.-?\d+\.mca$/.test(name));
        }
        getExporter(world,settings) { return new JavaWorldExporter(world,settings); }
        getDefaultExportSettings() { return new JavaExportSettings(); }
        getDefaultExportDir(platform) { return manager.getDefaultExportDir(platform); }
        selectBackupDir(dir) { return new File(dir.getParentFile() ?? ".","backups"); }
        getDimensionDir(platform,dir,id) {
            if (![0,1,2].includes(id)) throw new RangeError("Dimension "+id+" not supported");
            const version=platform.getAttribute(plugin.ATTRIBUTE_MC_VERSION);
            if (version.isAtLeast(v261))
                return new File(dir,"dimensions/minecraft/"+["overworld","the_nether","the_end"][id]);
            return id===0 ? dir : new File(dir,id===1?"DIM-1":"DIM1");
        }
    }
    types.set("org.pepsoft.worldpainter.platforms.JavaPlatformProvider",JavaPlatformProvider);
    const provider=new JavaPlatformProvider();
    manager.createChunk=(platform,x,z,min,max)=>manager.getPlatformProvider(platform).createChunk(platform,x,z,min,max);
    manager.getPlatformProvider=platform=>manager.getAllPlatforms().contains(platform)?provider:null;
    manager.getPostProcessor=platform=>manager.getPlatformProvider(platform).getPostProcessor(platform);
    manager.getExporter=(world,settings)=>provider.getExporter(world,settings);
    return (world,dir)=>{
        const name=world.getName();
        if (!new File(dir).isDirectory()) throw new ScriptException("Directory "+dir+" does not exist or is not a directory");
        const exporter=new JavaWorldExporter(world);
        if (bundled) exporter.setSkipUndo(true);
        return run(exporter,dir,name,exporter.selectBackupDir(dir,name),null,false);
    };
};
