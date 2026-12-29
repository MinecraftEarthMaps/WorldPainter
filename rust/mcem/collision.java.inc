        if (placement == Placement.ON_LAND && collisionMode == COLLISION_MODE_NONE) return true;
        int[] flags = new int[Math.multiplyExact(dimensions.x,Math.multiplyExact(dimensions.y,dimensions.z))];
        int count=0;
        for(int dx=0;dx<dimensions.x;dx++) for(int dy=0;dy<dimensions.y;dy++) {
            int wx=x+dx+offset.x, wy=y+dy+offset.y;
            int surface=dimension.getIntHeightAt(wx,wy);
            for(int dz=0;dz<dimensions.z;dz++) {
                if(!object.getMask(dx,dy,dz)) continue;
                Material block=object.getMaterial(dx,dy,dz);
                if(block.veryInsubstantial) continue;
                int wz=z+dz+offset.z;
                if(wz<minZ || wz>=maxHeight) flags[count++]=1;
                else if(wz<=surface) flags[count++]=2;
                else {
                    Material existing=world.getMaterialAt(wx,wy,wz);
                    flags[count++]=(existing.veryInsubstantial?4:0)
                        | (existing.empty?8:0) | (existing.isNamedOneOf(AIR_AND_FLUIDS)?16:0)
                        | (wouldConnect(world,wx,wy,wz,block)?32:0);
                }
            }
        }
        return fits(flags,count,collisionMode,placement==Placement.FLOATING,collideWithFloor);
    }

    private static native boolean fits(int[] flags,int count,int mode,boolean floating,boolean floor);
    private static native int[] decisions(int[] flags,int mode,boolean extend,boolean obliterate);
    static { System.loadLibrary("wp_slope"); }
