// Adapted from the shadcn Message and AI Elements queue/prompt-input registries.
// Layout is styled locally for the narrow native panel. See THIRD_PARTY.md.
import React from "react";
export const Message = ({ align = "start", ...props }) => (
  <div data-slot="message" data-align={align} {...props} />
);
export const MessageContent = props => (
  <div data-slot="message-content" {...props} />
);
export const QueueItem = props => <li className="queue-item" {...props} />;
export const PromptInputTools = props => <div className="tools" {...props} />;
