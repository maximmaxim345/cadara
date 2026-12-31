/// `items` in pieces that each fit a buffer of `limit` bytes, the `max_buffer_size` of the
/// device, and none without any.
///
/// A larger buffer is a validation error, which ends the app. So anything that grows with the
/// whole model is uploaded in pieces.
pub fn buffer_pieces<T>(items: &[T], limit: u64) -> std::slice::Chunks<'_, T> {
    let most = limit.min(u64::from(u32::MAX)) / size_of::<T>().max(1) as u64;
    items.chunks(usize::try_from(most).unwrap_or(usize::MAX).max(1))
}
