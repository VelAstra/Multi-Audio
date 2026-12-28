#[test]
fn spsc_ring_wrap_around_and_zero_loss_frame_counts() {
    let capacity = 64usize;
    let (mut prod, mut cons) = rtrb::RingBuffer::<[f32; 2]>::new(capacity);

    assert_eq!(prod.slots(), capacity);
    assert_eq!(cons.slots(), 0);
    assert!(cons.pop().is_err());

    // Push in odd-sized batches across multiple wrap-around boundaries
    let total_frames = 5_000usize;
    let mut next_write = 0usize;
    let mut next_read = 0usize;
    let batch_sizes = [7usize, 19, 3, 29, 13, 1, 31];
    let mut batch_idx = 0usize;

    while next_read < total_frames {
        if next_write < total_frames {
            let want = batch_sizes[batch_idx % batch_sizes.len()].min(total_frames - next_write);
            let avail = prod.slots().min(want);
            if avail > 0 {
                let chunk = prod.write_chunk_uninit(avail).unwrap();
                let start = next_write;
                chunk.fill_from_iter((0..avail).map(|i| {
                    let v = (start + i) as f32;
                    [v, -v]
                }));
                next_write += avail;
            }
        }

        let want_read = batch_sizes[(batch_idx + 2) % batch_sizes.len()];
        let avail_read = cons.slots().min(want_read);
        if avail_read > 0 {
            let chunk = cons.read_chunk(avail_read).unwrap();
            let (s0, s1) = chunk.as_slices();
            for frame in s0.iter().chain(s1.iter()) {
                let expected = next_read as f32;
                assert_eq!(frame[0], expected);
                assert_eq!(frame[1], -expected);
                next_read += 1;
            }
            chunk.commit_all();
        }
        batch_idx += 1;
    }

    assert_eq!(next_write, total_frames);
    assert_eq!(next_read, total_frames);
    assert_eq!(cons.slots(), 0);
    assert_eq!(prod.slots(), capacity);
}

#[test]
fn spsc_ring_full_and_empty_boundaries() {
    let capacity = 16usize;
    let (mut prod, mut cons) = rtrb::RingBuffer::<[f32; 2]>::new(capacity);

    for i in 0..capacity {
        prod.push([i as f32, (i as f32) * 2.0]).unwrap();
    }
    assert_eq!(prod.slots(), 0);
    assert!(matches!(
        prod.push([99.0, 99.0]),
        Err(rtrb::PushError::Full([99.0, 99.0]))
    ));

    // Pop half, push half (forces ring index wrap-around)
    for i in 0..8 {
        assert_eq!(cons.pop().unwrap(), [i as f32, (i as f32) * 2.0]);
    }
    assert_eq!(prod.slots(), 8);

    for i in 16..24 {
        prod.push([i as f32, (i as f32) * 2.0]).unwrap();
    }
    assert_eq!(prod.slots(), 0);

    for i in 8..24 {
        assert_eq!(cons.pop().unwrap(), [i as f32, (i as f32) * 2.0]);
    }
    assert_eq!(cons.slots(), 0);
    assert!(cons.pop().is_err());
}
