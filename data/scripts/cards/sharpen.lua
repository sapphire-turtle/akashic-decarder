return {
  target = "ally_unit",
  on_play = function(ctx, self, target)
    ctx:add_token(target, "attack", 2)
  end,
}
