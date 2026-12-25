use super::*;
use crate::transfer::{apply_split, segments::partition};
use proptest::prelude::*;

proptest! {
    #[test]
    fn exact_coverage_after_interleaved_splits(
        size in 1..=u64::MAX, workers in 1u16..=64,
        minimum in 1u64..=1<<21,
        ops in prop::collection::vec((any::<usize>(),any::<u64>()),1..100)
    ) {
        let p=DynamicConfig{minimum_bytes:NonZeroU64::new(minimum).unwrap(),..Default::default()};
        let mut plan:Vec<_>=partition(size,p.initial(size,workers)).unwrap().into_iter().map(|span|(span,span.start())).collect();
        let mut written=0;
        for (slot,amount) in ops{
            let index=slot%plan.len();
            let (span,next)=plan[index];
            let n=amount%(span.end()-next).max(1);
            written+=n;
            let at=next+n;
            plan[index].1=at;
            if let Some(cut)=p.cut(at,span.end()){
                prop_assert!(cut-at>=minimum && span.end()-cut>=minimum);
                apply_split(&mut plan,index,at,cut).unwrap();
            }
            let mut order=plan.clone();
            order.sort_by_key(|(s,_)|s.start());
            let mut cursor=0;
            let mut observed=0;
            for (s,next) in order{
                prop_assert_eq!(cursor,s.start());
                prop_assert!((cursor..=s.end()).contains(&next));
                observed+=next-cursor;
                cursor=s.end();
            }
            prop_assert_eq!(cursor,size);
            prop_assert_eq!(observed,written);
        }
        prop_assert_eq!(written+plan.iter().map(|(s,n)|s.end()-n).sum::<u64>(),size);
    }
    #[test]
    fn stale_writer_boundaries_are_atomic(at in 1u64..1000000,delta in 1u64..10000){
        let mut plan=vec![(Span::new(0,at+2*delta).unwrap(),at)];
        let original=plan.clone();
        for (offset,cut) in [(at-1,at+delta),(at+1,at+delta),(at,at),(at,at+2*delta)]{
            prop_assert_eq!(apply_split(&mut plan,0,offset,cut),Err(Error::InvalidSegment));
            prop_assert_eq!(&plan,&original);
        }
    }
}

#[test]
fn avoid_expensive_requests_and_slow_helpers() {
    let mut e = Entry::new(Span::new(0, 10 * 1024 * 1024).unwrap(), 0);
    e.lease.offset.store(1024 * 1024, Ordering::Release);
    let now = e.started + Duration::from_secs(1);
    e.sample(now);
    let p = DynamicConfig::default();
    assert!(e.gain(p, 1e7, now, 256 * 1024).is_none());
    e.lease.ready(Duration::from_millis(10));
    assert!(e.gain(p, 1e7, now, 256 * 1024).is_some());
    assert!(e.gain(p, 1e4, now, 256 * 1024).is_none());
    e.lease.ready(Duration::from_secs(3));
    assert!(e.gain(p, 1e7, now, 256 * 1024).is_none());
    assert_eq!(p.initial(99, 64), 1);
    assert_eq!(p.initial(4 * 1024 * 1024, 64), 4);
    assert_eq!(p.initial(4 * 1024 * 1024, 2), 2);
}
