// SPDX-License-Identifier: GPL-3.0-or-later
// All receiver identities and callbacks live on the QuickJS thread.
globalThis.__exportProgress=function(types,ProgressReceiver) {
    const f=Math.fround;
    let forwarding=false;
    class SubProgressReceiver extends ProgressReceiver {
        constructor(parent,message,offset,extent) {
            super();
            if (arguments.length===3) [message,offset,extent]=[null,message,offset];
            this.offset=f(offset);
            this.extent=f(extent);
            if (!(this.offset>=0 && this.offset<=1 && this.extent>0)) throw new RangeError("IllegalArgumentException");
            this.parent=parent;
            this.lastMessage=message;
            this.creationTrace=new Error("Creation");
            this.listeners=[];
            this.started=false;
        }
        getParent() { return this.parent; }
        getLastMessage() { return this.lastMessage; }
        getCreationTrace() { return this.creationTrace; }
        addListener(listener) { this.listeners.push(listener); }
        removeListener(listener) {
            const i=this.listeners.indexOf(listener);
            if (i>=0) this.listeners.splice(i,1);
        }
        start() {
            if (this.started) return;
            this.parent.subProgressStarted?.(this);
            this.started=true;
        }
        setProgress(value) {
            this.start();
            value=f(value);
            const mapped=f(this.offset+f(value*this.extent));
            this.parent.setProgress(Math.min(1,Math.max(0,mapped)));
            for (const listener of this.listeners) listener.setProgress(value);
        }
        setMessage(message) {
            if (forwarding) return;
            forwarding=true;
            try {
                this.start();
                this.parent.setMessage(message);
                for (const listener of this.listeners) listener.setMessage(message);
                this.lastMessage=message;
            } finally { forwarding=false; }
        }
        exceptionThrown(error) {
            if (forwarding) return;
            forwarding=true;
            try {
                this.parent.exceptionThrown(error);
                for (const listener of this.listeners) listener.exceptionThrown(error);
            } finally { forwarding=false; }
        }
        checkForCancellation() { this.parent.checkForCancellation(); }
        done() { for (const listener of this.listeners) listener.done(); }
        reset() { throw new Error("UnsupportedOperationException: Not supported"); }
        subProgressStarted(child) { this.parent.subProgressStarted?.(child); }
    }
    types.set("org.pepsoft.util.SubProgressReceiver",SubProgressReceiver);

    // ParallelProgressManager averages the current fraction of every task,
    // including the unstarted regions. Float operations round at each step.
    function parallel(parent,count) {
        const values=new Float32Array(count);
        let next=0;
        return ()=>{
            const slot=next++;
            return new ProgressReceiver({
                setProgress(value) {
                    values[slot]=value;
                    let sum=0;
                    for (let i=0;i<count;i++) sum=f(sum+values[i]);
                    parent.setProgress(f(sum/f(count)));
                },
                setMessage:message=>parent.setMessage(message),
                subProgressStarted:child=>parent.subProgressStarted?.(child),
                exceptionThrown:error=>parent.exceptionThrown?.(error),
                checkForCancellation() {},
                reset() { throw new Error("UnsupportedOperationException: Not supported"); }
            });
        };
    }
    function region(parent,x,z,ceiling,name) {
        const root=new SubProgressReceiver(parent,0,0.9);
        root.setMessage("Exporting region "+x+","+z+" of "+name);
        return {
            Region:root,
            Terrain:new SubProgressReceiver(root,0,ceiling?0.225:0.45),
            Ceiling:new SubProgressReceiver(root,0.225,0.225),
            Layers:new SubProgressReceiver(root,0.45,ceiling?0.05:0.1),
            UpperLayers:new SubProgressReceiver(root,0.4,0.05),
            Post:new SubProgressReceiver(root,0.55,0.1),
            Properties:new SubProgressReceiver(root,0.65,0.35),
            Fixups:new SubProgressReceiver(parent,0.9,0.1)
        };
    }
    return (world,parent)=>{
        const running=new Map();
        let name=null,task;
        return encoded=>{
            const event=JSON.parse(encoded);
            if (event.Dimension) {
                const [id,fraction]=event.Dimension;
                if (fraction===0) {
                    if (name!=null) parent.reset();
                    name=world.getDimension(id).getName();
                    parent.setMessage("Exporting "+name+" dimension");
                } else {
                    // Both parallelExportRegions and exportDimension notify completion.
                    parent.setProgress(1);
                    parent.setProgress(1);
                }
            } else if (event.Regions!=null) {
                task=parallel(parent,event.Regions);
            } else if (event.Start) {
                const [i,[x,z],ceiling]=event.Start;
                running.set(i,region(task(),x,z,ceiling,name));
            } else if (event.End!=null) {
                running.delete(event.End);
            } else if (event.Remaining!=null) {
                parent.setMessage("Doing remaining fixups for "+name);
                parent.reset();
                running.get(event.Remaining).Fixups=parent;
            } else {
                const [i,pass,value,end]=event.Message ?? event.Fraction ?? event.Chunks;
                const receiver=running.get(i)[pass];
                if (event.Message) receiver.setMessage(value);
                else if (event.Fraction) receiver.setProgress(value);
                else for (let n=value+1;n<=end;n++) receiver.setProgress(f(n/1156));
            }
        };
    };
};
