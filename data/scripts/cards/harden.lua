return {
  target = "ally_unit",
  on_play = function(ctx, self, target)
    ctx:add_token(target, "defense", 2)
  end,
}
