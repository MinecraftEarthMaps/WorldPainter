            int size=Math.multiplyExact(dim.x, Math.multiplyExact(dim.y,dim.z));
            int[] flags=new int[size];
            Material[] materials=new Material[size];
            int i=0;
            for(int dx=0;dx<dim.x;dx++) for(int dy=0;dy<dim.y;dy++) {
                int wx=x+dx+offset.x, wy=y+dy+offset.y;
                int surface=dimension.getIntHeightAt(wx,wy);
                for(int dz=0;dz<dim.z;dz++,i++) {
                    int wz=z+dz+offset.z;
                    if(!object.getMask(dx,dy,dz) || wz<minHeight+(bottomless||obliterate?0:1)) continue;
                    Material original=object.getMaterial(dx,dy,dz);
                    Material material=replaceBlocks && original==replaceMaterial ? AIR : original;
                    materials[i]=material;
                    flags[i]=1 | (wz<=surface?2:0) | (material.veryInsubstantial?4:0)
                        | (world.getMaterialAt(wx,wy,wz).veryInsubstantial?8:0)
                        | (dz==0 && surface!=Integer.MIN_VALUE?16:0);
                }
            }
            int[] plan=decisions(flags,undergroundMode,extendFoundation,obliterate);
            for(i=0;i<size;i++) {
                if(plan[i]==0) continue;
                int wx=x+offset.x+i/dim.z/dim.y, wy=y+offset.y+i/dim.z%dim.y, wz=z+offset.z+i%dim.z;
                if((plan[i]&1)!=0)
                    placeBlock(world,wx,wy,wz,materials[i],leafDecayMode,waterLoggedLeaves,connectBlocks,manageWaterlogged);
                if((plan[i]&2)!=0) {
                    for(int leg=wz-1;leg>=minHeight && world.getMaterialAt(wx,wy,leg).veryInsubstantial;leg--)
                        placeBlock(world,wx,wy,leg,materials[i],leafDecayMode,waterLoggedLeaves,connectBlocks,manageWaterlogged);
                }
            }
