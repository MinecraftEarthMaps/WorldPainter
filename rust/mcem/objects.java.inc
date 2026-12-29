            NativeObjects sampler = new NativeObjects(dimension,minecraftWorld,layer) {
                @Override void stamp(int index,int x,int y,int z,int orientation,boolean floating) {
                    WPObject object=models.get(index);
                    if ((orientation & 4)!=0) object=new MirroredObject(object,(orientation&8)!=0,platform);
                    if ((orientation & 3)!=0) object=new RotatedObject(object,orientation&3,platform);
                    Placement placement=floating ? Placement.FLOATING : Placement.ON_LAND;
                    if (!isSane(object,x,y,z,minHeight,maxHeight)) return;
                    prepareForExport(object,dimension);
                    if (!isRoom(minecraftWorld,dimension,object,x,y,z,placement)) return;
                    if (!fitsInExportedArea(exportedArea,object,x,y)) {
                        fixups.add(new WPObjectFixup(object,x,y,z,placement));
                        deferred.increment();
                    } else {
                        renderObject(minecraftWorld,dimension,platform,object,x,y,z);
                        rendered.increment();
                    }
                }
            };
            for (int x=area.x;x<area.x+area.width;x+=16)
                for (int y=area.y;y<area.y+area.height;y+=16)
                    if(dimension.isTilePresent(x>>TILE_SIZE_BITS,y>>TILE_SIZE_BITS))
                        sampler.chunk(x,y,minHeight,maxHeight);
