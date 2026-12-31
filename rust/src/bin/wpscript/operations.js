// SPDX-License-Identifier: GPL-3.0-or-later
// ScriptingContext checks for unfinished operations before constructing the
// next one. Calling a public operation constructor directly skips that check,
// but go() still marks the supplied context ready, even if execution fails.
globalThis.__scriptingBindings=function(commands,Layer,enumType,version) {
    const prefix="org.pepsoft.worldpainter.tools.scripts.";
    const types=new Map(), states=new WeakMap(), operationTypes=new Map();
    function register(name,type) {
        Object.defineProperties(type,{
            getName:{value:()=>prefix+name},
            getSimpleName:{value:()=>name.slice(name.lastIndexOf("$")+1)},
            isInstance:{value:value=>value instanceof type},
            isAssignableFrom:{value:other=>type===other || other?.prototype instanceof type}
        });
        types.set(prefix+name,type);
        return type;
    }
    class ScriptException extends Error {
        constructor(message,cause=null) {
            super(message);
            this.name=prefix+"ScriptException";
            this.cause=cause;
        }
        getMessage() { return this.message; }
        getCause() { return this.cause; }
        getClass() { return ScriptException; }
    }
    class InterruptedException extends Error {}
    class ScriptingContext {
        constructor(commandLine) {
            Object.defineProperty(this,"commandLine",{value:!!commandLine,enumerable:true});
            states.set(this,{ready:true,last:null});
            for (const name of Object.keys(commands)) {
                this[name]=(...args)=>{
                    this.checkGoCalled(name);
                    return construct(this,name,args);
                };
            }
        }
        getClass() { return ScriptingContext; }
        getVersion() { return version; }
        get version() { return version; }
        isInterrupted() { return false; }
        checkForInterrupt() { if (this.isInterrupted()) throw new InterruptedException(); }
        checkGoCalled(name) {
            const state=states.get(this);
            if (!state.ready) throw new Error("You forgot to invoke go() on the "+state.last+"() operation");
            state.ready=false;
            state.last=name;
        }
    }
    class Operation {
        constructor(implementation) {
            this.go=typeof implementation==="function" ? implementation : implementation.go.bind(implementation);
        }
        getClass() { return this.constructor; }
    }
    class AbstractOperation extends Operation {}
    register("Operation",Operation);
    register("AbstractOperation",AbstractOperation);
    register("ScriptingContext",ScriptingContext);
    register("ScriptException",ScriptException);
    ScriptingContext.InterruptedException=register("ScriptingContext$InterruptedException",InterruptedException);

    function construct(context,name,args) {
        const state=states.get(context);
        if (!state) throw new TypeError("Expected ScriptingContext");
        const builder=commands[name](...args);
        Object.setPrototypeOf(builder,operationTypes.get(name).prototype);
        const run=builder.go;
        builder.go=()=>{
            state.ready=true;
            return run();
        };
        return builder;
    }
    const constructors=new Set(["createFilter","getBiomeId","saveWorld","exportWorld","installCustomTerrain"]);
    const mappingNames=["applyHeightMap","applyLayer","applyTerrain"];
    const aliases={createWorld:"ImportHeightMapOp",getMapFormat:"GetPlatformOp"};
    for (const method of Object.keys(commands)) {
        if (mappingNames.includes(method)) continue;
        const name=aliases[method] ?? method[0].toUpperCase()+method.slice(1)+"Op";
        const type=class extends AbstractOperation {
            constructor(context,...args) {
                if (!constructors.has(method)) throw new TypeError(name+" has no public constructor");
                return construct(context,method,args);
            }
        };
        Object.defineProperty(type,"name",{value:name});
        operationTypes.set(method,register(name,type));
    }
    class MappingOp extends AbstractOperation {
        constructor(context,source) {
            const name=source instanceof Layer ? "applyLayer" :
                typeof source==="number" ? "applyTerrain" : "applyHeightMap";
            return construct(context,name,[source]);
        }
    }
    register("MappingOp",MappingOp);
    for (const name of mappingNames) operationTypes.set(name,MappingOp);
    const mergeType=enumType(["MERGE_CHUNKS","BIOMES_ONLY","REPLACE_CHUNKS"]);
    operationTypes.get("mergeWorld").MergeType=mergeType;
    types.set(prefix+"MergeWorldOp$MergeType",mergeType);
    return {types,ScriptException,ScriptingContext};
};
