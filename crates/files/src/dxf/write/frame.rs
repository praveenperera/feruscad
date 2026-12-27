//! Everything in a DXF file around its entities: the header, the tables and the objects that
//! AutoCAD 2000 expects

use feruscad_kernel::{Bounds2, v2};

use super::groups::Groups;
use crate::PartName;
use crate::blueprint::LayerName;

/// The block record of the model, which owns all entities
pub(super) const MODEL: u32 = 0x17;
/// The table of the layers
const LAYERS: u32 = 0x2;
/// The style in which layers are printed
const PRINT_STYLE: u32 = 0x13;
/// The first layer after layer 0, which every file has
const FIRST_LAYER: u32 = 0x100;

/// The handle of the first entity in a file with so many layers, which come right before it
pub(super) fn first_entity(layer_count: usize) -> u32 {
    FIRST_LAYER + layer_count as u32
}

/// Shape of the window that a program opens the drawing in
const WINDOW: f64 = 1.6;

/// The tables before the one of the layers
const FIRST_TABLES: &str = "\
0 TABLE
2 LTYPE
5 5
330 0
100 AcDbSymbolTable
70 3
0 LTYPE
5 14
330 5
100 AcDbSymbolTableRecord
100 AcDbLinetypeTableRecord
2 ByBlock
70 0
3
72 65
73 0
40 0.0
0 LTYPE
5 15
330 5
100 AcDbSymbolTableRecord
100 AcDbLinetypeTableRecord
2 ByLayer
70 0
3
72 65
73 0
40 0.0
0 LTYPE
5 16
330 5
100 AcDbSymbolTableRecord
100 AcDbLinetypeTableRecord
2 Continuous
70 0
3 Solid line
72 65
73 0
40 0.0
0 ENDTAB";

/// The tables after the one of the layers, and the empty blocks of the model and the sheet
const LAST_TABLES: &str = "\
0 TABLE
2 STYLE
5 3
330 0
100 AcDbSymbolTable
70 1
0 STYLE
5 11
330 3
100 AcDbSymbolTableRecord
100 AcDbTextStyleTableRecord
2 Standard
70 0
40 0.0
41 1.0
50 0.0
71 0
42 2.5
3 txt
4
0 ENDTAB
0 TABLE
2 VIEW
5 6
330 0
100 AcDbSymbolTable
70 0
0 ENDTAB
0 TABLE
2 UCS
5 7
330 0
100 AcDbSymbolTable
70 0
0 ENDTAB
0 TABLE
2 APPID
5 9
330 0
100 AcDbSymbolTable
70 1
0 APPID
5 12
330 9
100 AcDbSymbolTableRecord
100 AcDbRegAppTableRecord
2 ACAD
70 0
0 ENDTAB
0 TABLE
2 DIMSTYLE
5 A
330 0
100 AcDbSymbolTable
70 1
100 AcDbDimStyleTable
0 DIMSTYLE
105 27
330 A
100 AcDbSymbolTableRecord
100 AcDbDimStyleTableRecord
2 Standard
70 0
0 ENDTAB
0 TABLE
2 BLOCK_RECORD
5 1
330 0
100 AcDbSymbolTable
70 2
0 BLOCK_RECORD
5 17
330 1
100 AcDbSymbolTableRecord
100 AcDbBlockTableRecord
2 *Model_Space
340 22
0 BLOCK_RECORD
5 1B
330 1
100 AcDbSymbolTableRecord
100 AcDbBlockTableRecord
2 *Paper_Space
340 1E
0 ENDTAB
0 ENDSEC
0 SECTION
2 BLOCKS
0 BLOCK
5 18
330 17
100 AcDbEntity
8 0
100 AcDbBlockBegin
2 *Model_Space
70 0
10 0.0
20 0.0
30 0.0
3 *Model_Space
1
0 ENDBLK
5 19
330 17
100 AcDbEntity
8 0
100 AcDbBlockEnd
0 BLOCK
5 1C
330 1B
100 AcDbEntity
67 1
8 0
100 AcDbBlockBegin
2 *Paper_Space
70 0
10 0.0
20 0.0
30 0.0
3 *Paper_Space
1
0 ENDBLK
5 1D
330 1B
100 AcDbEntity
67 1
8 0
100 AcDbBlockEnd
0 ENDSEC
0 SECTION
2 ENTITIES";

const OBJECTS: &str = "\
0 ENDSEC
0 SECTION
2 OBJECTS
0 DICTIONARY
5 C
330 0
100 AcDbDictionary
281 1
3 ACAD_GROUP
350 D
3 ACAD_LAYOUT
350 1A
3 ACAD_PLOTSTYLENAME
350 E
0 DICTIONARY
5 D
330 C
100 AcDbDictionary
281 1
0 DICTIONARY
5 1A
330 C
100 AcDbDictionary
281 1
3 Layout1
350 1E
3 Model
350 22
0 ACDBDICTIONARYWDFLT
5 E
330 C
100 AcDbDictionary
281 1
3 Normal
350 13
100 AcDbDictionaryWithDefault
340 13
0 ACDBPLACEHOLDER
5 13
330 E";

/// The name, the handle, the block and the flags of both layouts in their order
const LAYOUTS: [(&str, u32, u32, u32); 2] =
    [("Model", 0x22, MODEL, 1712), ("Layout1", 0x1E, 0x1B, 688)];

/// A row in the table of the layers
pub(super) struct LayerRow<'a> {
    pub(super) name: &'a LayerName,
    pub(super) color: u8,
    pub(super) is_printed: bool,
}

/// Everything that a file says
pub(super) struct File<'a> {
    pub(super) title: &'a PartName,
    pub(super) bounds: Bounds2,
    pub(super) layers: Vec<LayerRow<'a>>,
    pub(super) entities: Groups,
    /// No entity has it yet
    pub(super) next_handle: u32,
}

impl File<'_> {
    pub(super) fn into_text(self) -> String {
        let mut out = Groups::default();
        out.name(999, &self.title.to_string());
        self.header(&mut out);
        // a file has this section even when it is empty
        out.all("0 SECTION\n2 CLASSES\n0 ENDSEC\n0 SECTION\n2 TABLES");
        self.window(&mut out);
        out.all(FIRST_TABLES);
        self.layers(&mut out);
        out.all(LAST_TABLES);
        out.append(&self.entities);
        out.all(OBJECTS);
        self.layouts(&mut out);
        out.all("0 ENDSEC\n0 EOF");
        out.into_text()
    }

    fn header(&self, out: &mut Groups) {
        let (low, high) = (self.bounds.low(), self.bounds.high());
        out.all("0 SECTION\n2 HEADER\n9 $ACADVER\n1 AC1015\n9 $DWGCODEPAGE\n3 ANSI_1252");
        out.text(9, "$INSBASE");
        out.point(10, v2(0.0, 0.0));
        out.text(9, "$EXTMIN");
        out.point(10, low);
        out.text(9, "$EXTMAX");
        out.point(10, high);
        out.text(9, "$LIMMIN");
        out.flat_point(10, low);
        out.text(9, "$LIMMAX");
        out.flat_point(10, high);
        // 4 stands for millimeters, and 1 for the metric system
        out.all("9 $INSUNITS\n70 4\n9 $MEASUREMENT\n70 1\n9 $LUNITS\n70 2");
        out.text(9, "$HANDSEED");
        out.handle(5, self.next_handle);
        out.text(0, "ENDSEC");
    }

    /// The window of the model, which shows the whole drawing when a program opens the file
    fn window(&self, out: &mut Groups) {
        let b = self.bounds;
        let height = 1.1 * b.height().max(b.width() / WINDOW).max(1.0);
        out.all(
            "0 TABLE\n2 VPORT\n5 8\n330 0\n100 AcDbSymbolTable\n70 1\n0 VPORT\n5 23\n330 8\n\
             100 AcDbSymbolTableRecord\n100 AcDbViewportTableRecord\n2 *Active\n70 0\n\
             10 0.0\n20 0.0\n11 1.0\n21 1.0",
        );
        out.flat_point(12, b.center());
        out.all(
            "13 0.0\n23 0.0\n14 10.0\n24 10.0\n15 10.0\n25 10.0\n16 0.0\n26 0.0\n36 1.0\n\
             17 0.0\n27 0.0\n37 0.0",
        );
        out.length(40, height);
        out.length(41, WINDOW);
        out.all(
            "42 50.0\n43 0.0\n44 0.0\n50 0.0\n51 0.0\n71 0\n72 100\n73 1\n74 3\n75 0\n76 0\n\
             77 0\n78 0\n0 ENDTAB",
        );
    }

    fn layers(&self, out: &mut Groups) {
        out.all("0 TABLE\n2 LAYER");
        out.handle(5, LAYERS);
        out.all("330 0\n100 AcDbSymbolTable");
        let is_ground = |l: &&LayerRow<'_>| l.name.as_str() == "0";
        let ground = self.layers.iter().find(is_ground);
        let others = self.layers.iter().filter(|l| !is_ground(l));
        out.count(70, 1 + others.clone().count());
        layer(
            out,
            0x10,
            "0",
            ground.map_or(7, |l| l.color),
            ground.is_none_or(|l| l.is_printed),
        );
        for (handle, l) in (FIRST_LAYER..).zip(others) {
            layer(out, handle, l.name.as_str(), l.color, l.is_printed);
        }
        out.text(0, "ENDTAB");
    }

    /// The model and one empty sheet of paper, which every file has
    fn layouts(&self, out: &mut Groups) {
        let (low, high) = (self.bounds.low(), self.bounds.high());
        for (order, (name, handle, block, flags)) in LAYOUTS.into_iter().enumerate() {
            out.text(0, "LAYOUT");
            out.handle(5, handle);
            out.all("330 1A\n100 AcDbPlotSettings\n1\n2 none_device\n4\n6");
            for code in 40..=49 {
                out.length(code, 0.0);
            }
            out.all("140 0.0\n141 0.0\n142 1.0\n143 1.0");
            out.text(70, flags);
            out.all("72 0\n73 0\n74 5\n7\n75 16\n147 1.0\n148 0.0\n149 0.0\n100 AcDbLayout");
            out.text(1, name);
            out.count(70, 1);
            out.count(71, order);
            out.flat_point(10, low);
            out.flat_point(11, high);
            out.point(12, v2(0.0, 0.0));
            out.point(14, low);
            out.point(15, high);
            out.length(146, 0.0);
            out.all("13 0.0\n23 0.0\n33 0.0\n16 1.0\n26 0.0\n36 0.0\n17 0.0\n27 1.0\n37 0.0\n76 0");
            out.handle(330, block);
        }
    }
}

fn layer(out: &mut Groups, handle: u32, name: &str, color: u8, is_printed: bool) {
    out.text(0, "LAYER");
    out.handle(5, handle);
    out.handle(330, LAYERS);
    out.all("100 AcDbSymbolTableRecord\n100 AcDbLayerTableRecord");
    out.name(2, name);
    out.count(70, 0);
    out.text(62, color);
    out.text(6, "Continuous");
    if !is_printed {
        out.count(290, 0);
    }
    out.text(370, -3);
    out.handle(390, PRINT_STYLE);
}
