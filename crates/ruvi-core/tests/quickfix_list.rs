#![forbid(unsafe_code)]
//! Moving through a quickfix list.

use ruvi_core::coords::BufferRow;
use ruvi_core::quickfix::{DiagSeverity, LocationList, QuickfixEntry, QuickfixList};

#[test]
fn quickfix_and_location_list_push_first_last_prev_next() {
    let mut qf: LocationList = QuickfixList::new();
    assert!(qf.is_empty());
    assert_eq!(qf.first(), None);
    assert_eq!(qf.last(), None);

    for i in 0..3 {
        qf.push(QuickfixEntry {
            path: format!("f{i}.rs").into(),
            buffer_id: None,
            row: BufferRow(i),
            col: i,
            text: format!("err {i}"),
            severity: DiagSeverity::Error,
            code: None,
        });
    }
    assert_eq!(qf.len(), 3);
    assert_eq!(qf.first().unwrap().row, BufferRow(0));
    assert_eq!(qf.next().unwrap().row, BufferRow(1));
    assert_eq!(qf.last().unwrap().row, BufferRow(2));
    assert_eq!(qf.prev().unwrap().row, BufferRow(1));
}
