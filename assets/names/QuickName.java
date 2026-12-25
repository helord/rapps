package com.reandroid.dex.smali;

import java.io.File;
import java.io.IOException;

/**
 * Part of rapps, not of APKEditor. Stands in for File.getCanonicalFile() where APKEditor names the
 * smali files. Windows takes long to tell the real name of a file, and APKEditor asks several times
 * for each class. For a plain name the answer is the name itself: APKEditor already keeps names
 * apart that differ only in case. For any other name the system is asked as before.
 */
final class QuickName {
    static File of(File f) throws IOException {
        String n = f.getName();
        for (int i = 0; i < n.length(); i++) {
            char c = n.charAt(i);
            if (!(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || "_$-.#".indexOf(c) >= 0)) {
                return f.getCanonicalFile();
            }
        }
        return f.getAbsoluteFile();
    }
}
