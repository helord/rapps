package com.reandroid.archive;

import com.reandroid.arsc.base.Block;
import com.reandroid.arsc.base.BlockRefresh;
import com.reandroid.utils.Crc32OutputStream;
import java.io.BufferedOutputStream;
import java.io.IOException;
import java.io.OutputStream;

/**
 * From APKEditor 1.4.9 (Apache License 2.0), changed by rapps: only write() differs. The resource
 * table consists of millions of pieces of a few bytes. When it goes into the APK uncompressed,
 * APKEditor hands each to the system on its own, which takes about a second for each MB. Here they
 * are collected first. What gets compressed goes the old way: the bytes that come out of the
 * compression depend on how it is fed.
 */
public class BlockInputSource<T extends Block> extends ByteInputSource {
    private final T mBlock;

    public BlockInputSource(String name, T block) {
        super(new byte[0], name);
        this.mBlock = block;
    }

    public BlockInputSource(InputSource source, T block) {
        this(source.getAlias(), block);
        setMethod(source.getMethod());
        setSort(source.getSort());
    }

    public T getBlock() {
        T block = this.mBlock;
        if (block instanceof BlockRefresh) {
            ((BlockRefresh) block).refresh();
        }
        return block;
    }

    @Override
    public long getLength() throws IOException {
        return getBlock().countBytes();
    }

    @Override
    public long getCrc() throws IOException {
        T block = getBlock();
        Crc32OutputStream out = new Crc32OutputStream();
        block.writeBytes(out);
        return out.getValue();
    }

    @Override
    public long write(OutputStream out) throws IOException {
        if (getMethod() != Archive.STORED) {
            return getBlock().writeBytes(out);
        }
        BufferedOutputStream all = new BufferedOutputStream(out, 1 << 16);
        long n = getBlock().writeBytes(all);
        all.flush();
        return n;
    }

    @Override
    public byte[] getBytes() {
        return getBlock().getBytes();
    }
}
