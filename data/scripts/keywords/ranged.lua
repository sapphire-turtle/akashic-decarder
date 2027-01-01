-- Ranged: attacks from the back row, and reaches the enemy back row.
return {
  can_attack = function(ctx, self, n, value)
    return value or ctx:is_ready(self)
  end,
  can_reach = function(ctx, self, n, target, value)
    return true
  end,
}
