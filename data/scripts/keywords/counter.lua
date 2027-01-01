-- Counter: when attacked, strike back at the attacker with this unit's attack.
return {
  on_attacked = function(ctx, self, n, attacker)
    ctx:add_hit(self, attacker, ctx:attack(self))
  end,
}
