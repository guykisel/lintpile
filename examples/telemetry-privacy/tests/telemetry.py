def record(span, player):
    # ruleid: privacy/python-contact-attribute
    span.set_attribute("contact", player.email)
    # ruleid: privacy/python-contact-attribute
    span.set_attribute("other", player.phone_number)
    # ok: privacy/python-contact-attribute
    span.set_attribute("verified", player.email_verified)
    # ok: privacy/python-contact-attribute
    send_confirmation(player.email)
