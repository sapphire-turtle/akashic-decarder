-- Upkeep n: costs n energy at the start of your turn.
return {
  upkeep = function(ctx, self, n, value)
    return value + n
  end,
}
